//! The two routes a local file answers itself from what the server's jobs cut and the index probed: trickplay sheets (`GET /Videos/{id}/Trickplay/{width}/{n}.jpg`) and media segments (`GET /MediaSegments/{id}`, from chapter names: Intro, Recap, Outro). The manifest is part of the item (`local_dto`).
use crate::local_dto::{self, Target};
use crate::state::State;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use nocturne_core::source::SourceId;
use nocturne_local::chapters;
use serde_json::json;

const TICKS: f64 = 10_000_000.0;

/// A GUID-shaped id that stays the same for the same item and segment (clients only compare it).
fn guid(item: &str, kind: &str, start: i64) -> String {
    let mut h = [0xcbf2_9ce4_8422_2325_u64, 0x8422_2325_cbf2_9ce4];
    for (i, h) in h.iter_mut().enumerate() {
        for b in item
            .bytes()
            .chain(kind.bytes())
            .chain(start.to_le_bytes())
            .chain([i as u8])
        {
            *h = (*h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    let x = format!("{:016x}{:016x}", h[0], h[1]);
    format!(
        "{}-{}-{}-{}-{}",
        &x[..8],
        &x[8..12],
        &x[12..16],
        &x[16..20],
        &x[20..]
    )
}

/// The segments body for `item` (the id the client used), from the chapters of the file.
pub fn segments_json(
    item: &str,
    cs: &[nocturne_local::probe::Chapter],
    runtime: f64,
) -> serde_json::Value {
    let items: Vec<_> = chapters::segments(cs, runtime)
        .iter()
        .map(|s| {
            let (a, b) = ((s.start * TICKS) as i64, (s.end * TICKS) as i64);
            json!({"Id": guid(item, s.kind.name(), a), "ItemId": item, "Type": s.kind.name(), "StartTicks": a, "EndTicks": b})
        })
        .collect();
    json!({"Items": items, "TotalRecordCount": items.len(), "StartIndex": 0})
}

/// `None` when the request is neither of the two routes.
pub async fn local(
    st: &State,
    src: SourceId,
    member: &str,
    uri: &Uri,
    headers: &HeaderMap,
) -> Option<Response> {
    let segs: Vec<&str> = uri.path().split('/').collect();
    let lower = |i: usize| segs.get(i).map(|s| s.to_ascii_lowercase());
    let lid = match local_dto::parse_member(member) {
        Some(Target::File(_, lid)) => Some(lid),
        _ => None,
    };
    if lower(1).as_deref() == Some("mediasegments") {
        let (st2, item) = (st.clone(), segs.get(2).copied().unwrap_or("").to_string());
        let body = tokio::task::spawn_blocking(move || {
            local_dto::with_lib(&st2, src, |lib| {
                let p = lib.probe_of(lid?)?;
                Some(segments_json(
                    &item,
                    p.chapters.as_deref()?,
                    p.runtime_secs?,
                ))
            })
            .flatten()
            .unwrap_or_else(|| segments_json(&item, &[], 0.0))
        })
        .await
        .ok()?;
        return Some(axum::Json(body).into_response());
    }
    if lower(3).as_deref() == Some("trickplay") {
        let width: Option<u32> = segs.get(4).and_then(|w| w.parse().ok());
        let n: Option<u32> = segs
            .get(5)
            .and_then(|f| f.strip_suffix(".jpg"))
            .and_then(|n| n.parse().ok());
        let (Some(lid), Some(width), Some(n)) = (lid, width, n) else {
            return Some(StatusCode::NOT_FOUND.into_response());
        };
        let st2 = st.clone();
        let p = tokio::task::spawn_blocking(move || {
            local_dto::with_lib(&st2, src, |lib| lib.trickplay_sheet(lid, width, n)).flatten()
        })
        .await
        .ok()
        .flatten();
        return Some(match p {
            Some(p) => crate::stream::serve_file(&p, headers, false).await,
            None => StatusCode::NOT_FOUND.into_response(),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use nocturne_local::probe::Chapter;

    #[test]
    fn segments_body_has_the_jellyfin_shape() {
        let cs = vec![
            Chapter {
                title: "Intro".into(),
                start_secs: 0.0,
            },
            Chapter {
                title: "Scene".into(),
                start_secs: 90.5,
            },
        ];
        let b = segments_json("abc", &cs, 200.0);
        let it = &b["Items"][0];
        assert_eq!(
            (
                it["Type"].as_str(),
                it["StartTicks"].as_i64(),
                it["EndTicks"].as_i64()
            ),
            (Some("Intro"), Some(0), Some(905_000_000))
        );
        assert_eq!(b["TotalRecordCount"], 1);
        let id = it["Id"].as_str().unwrap();
        assert_eq!(id.len(), 36);
        assert_eq!(
            id,
            segments_json("abc", &cs, 200.0)["Items"][0]["Id"]
                .as_str()
                .unwrap()
        );
        assert_eq!(
            segments_json("abc", &[], 0.0)["Items"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
    }
}
