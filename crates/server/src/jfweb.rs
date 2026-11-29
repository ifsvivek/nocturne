//! Download of jellyfin-web for the gateway's `/web` (`POST /api/v1/gateway/web/install`), for servers with neither a distribution package nor a Jellyfin source. Only on request, never at start. The archive is the Debian package Jellyfin publishes on its download server (the jellyfin-web GitHub releases carry no built files), pinned by URL, size and sha256; it is unpacked with the system `tar` (and `xz`) into the server's data dir, never into a system directory.
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

pub struct Pin {
    pub url: &'static str,
    pub sha256: &'static str,
    /// Refuse anything larger (the package is 32 MB).
    pub max: u64,
    pub version: &'static str,
}

pub const PIN: Pin = Pin {
    url: "https://repo.jellyfin.org/files/server/debian/stable/v12.4/amd64/jellyfin-web_12.4%2Bdeb13_all.deb",
    sha256: "30561fda7e4ec2f48cfc86119b7bdf7f9fe319ebdc22069a5096ba4999198b64",
    max: 64 << 20,
    version: "12.4",
};

/// Where the web client sits inside the package.
const MEMBER: &str = "./usr/share/jellyfin/web";

/// The download server redirects to its mirrors: follow only https to `jellyfin.org` hosts (the sha256 decides anyway).
pub fn client() -> reqwest::Client {
    let policy = reqwest::redirect::Policy::custom(|a| {
        let u = a.url();
        let ok = u.scheme() == "https"
            && u.host_str()
                .is_some_and(|h| h == "jellyfin.org" || h.ends_with(".jellyfin.org"));
        if ok && a.previous().len() < 5 {
            a.follow()
        } else {
            a.stop()
        }
    });
    reqwest::Client::builder()
        .redirect(policy)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(600))
        .build()
        .unwrap_or_default()
}

/// Fetch `pin` and put the web client at `<dest>/web` with its version in `<dest>/version`, replacing an older copy only once the new one is complete.
pub async fn install(http: &reqwest::Client, pin: &Pin, dest: &Path) -> Result<(), String> {
    let mut resp = http
        .get(pin.url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("download failed: {}", e.without_url()))?;
    if resp.content_length().is_some_and(|n| n > pin.max) {
        return Err("the download is larger than expected".into());
    }
    let mut body = Vec::new();
    let mut hash = Sha256::new();
    while let Some(c) = resp
        .chunk()
        .await
        .map_err(|e| format!("download failed: {}", e.without_url()))?
    {
        if (body.len() + c.len()) as u64 > pin.max {
            return Err("the download is larger than expected".into());
        }
        hash.update(&c);
        body.extend_from_slice(&c);
    }
    let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != pin.sha256 {
        return Err("the download does not match the pinned checksum".into());
    }
    let (dest, version) = (dest.to_path_buf(), pin.version);
    tokio::task::spawn_blocking(move || {
        let data = ar_member(&body, "data.tar.xz").ok_or("not a jellyfin-web package")?;
        unpack(data, &dest, version)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// A member of an `ar` archive (a `.deb`).
fn ar_member<'a>(b: &'a [u8], name: &str) -> Option<&'a [u8]> {
    let mut at = b.strip_prefix(b"!<arch>\n").map(|_| 8)?;
    while at + 60 <= b.len() {
        let h = &b[at..at + 60];
        let size: usize = std::str::from_utf8(&h[48..58]).ok()?.trim().parse().ok()?;
        let start = at + 60;
        let data = b.get(start..start.checked_add(size)?)?;
        let n = std::str::from_utf8(&h[..16]).ok()?.trim_end();
        if n.trim_end_matches('/') == name {
            return Some(data);
        }
        at = start + size + size % 2;
    }
    None
}

/// `tar <args>` with `input` on stdin; its stdout.
fn tar(args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
    let mut c = Command::new("tar")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("tar: {e} (install tar and xz)"))?;
    let mut stdin = c.stdin.take().ok_or("tar: no stdin")?;
    let out = std::thread::scope(|s| {
        s.spawn(move || {
            let _ = stdin.write_all(input);
        });
        c.wait_with_output()
    })
    .map_err(|e| format!("tar: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "tar: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

fn unpack(data: &[u8], dest: &Path, version: &str) -> Result<(), String> {
    // Plain files and directories only: no link can point the copy (or the extraction) outside it.
    let list = tar(&["-tvJf", "-"], data)?;
    if String::from_utf8_lossy(&list)
        .lines()
        .any(|l| !l.starts_with(['-', 'd']))
    {
        return Err("the package holds links or special files".into());
    }
    let tmp = dest.with_extension("new");
    let _ = std::fs::remove_dir_all(&tmp);
    let web = tmp.join("web");
    let io = |e: std::io::Error| format!("{}: {e}", tmp.display());
    std::fs::create_dir_all(&web).map_err(io)?;
    let to = web.to_str().ok_or("data dir is not UTF-8")?;
    let strip = format!("--strip-components={}", MEMBER.split('/').count());
    let r = tar(
        &[
            "-xJf",
            "-",
            "-C",
            to,
            "--no-same-owner",
            "--no-same-permissions",
            &strip,
            MEMBER,
        ],
        data,
    )
    .and_then(|_| {
        if web.join("index.html").is_file() {
            Ok(())
        } else {
            Err("the package holds no web client".into())
        }
    })
    .and_then(|()| std::fs::write(tmp.join("version"), version).map_err(io));
    if let Err(e) = r {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    let _ = std::fs::remove_dir_all(dest);
    std::fs::rename(&tmp, dest).map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_is_https_and_the_upstream_package() {
        assert!(PIN.url.starts_with("https://repo.jellyfin.org/"));
        assert_eq!(PIN.sha256.len(), 64);
    }

    #[test]
    fn ar_members_are_found_by_name() {
        let a = deb(b"xyz");
        assert_eq!(ar_member(&a, "data.tar.xz"), Some(&b"xyz"[..]));
        assert_eq!(ar_member(&a, "control.tar.xz"), Some(&b""[..]));
        assert_eq!(ar_member(&a, "nope"), None);
        assert_eq!(ar_member(b"junk", "data.tar.xz"), None);
        assert_eq!(ar_member(&a[..a.len() - 2], "data.tar.xz"), None);
    }

    /// A `.deb`-shaped `ar` archive with `data` as data.tar.xz.
    pub fn deb(data: &[u8]) -> Vec<u8> {
        let mut out = b"!<arch>\n".to_vec();
        for (n, d) in [
            ("debian-binary", &b"2.0\n"[..]),
            ("control.tar.xz", b""),
            ("data.tar.xz", data),
        ] {
            out.extend(
                format!(
                    "{n:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
                    0,
                    0,
                    0,
                    644,
                    d.len()
                )
                .as_bytes(),
            );
            out.extend(d);
            if d.len() % 2 == 1 {
                out.push(b'\n');
            }
        }
        out
    }

    /// data.tar.xz of a package tree built by `f` under `root`.
    fn data_tar(f: impl FnOnce(&Path)) -> Vec<u8> {
        let t = tempfile::tempdir().unwrap();
        let web = t.path().join("usr/share/jellyfin/web");
        std::fs::create_dir_all(web.join("assets")).unwrap();
        std::fs::create_dir_all(t.path().join("usr/share/doc")).unwrap();
        std::fs::write(t.path().join("usr/share/doc/copyright"), "c").unwrap();
        f(&web);
        let out = t.path().join("data.tar.xz");
        let ok = Command::new("tar")
            .args([
                "-cJf",
                out.to_str().unwrap(),
                "-C",
                t.path().to_str().unwrap(),
                "./usr",
            ])
            .status()
            .unwrap()
            .success();
        assert!(ok);
        std::fs::read(out).unwrap()
    }

    fn sha(b: &[u8]) -> &'static str {
        let s: String = Sha256::digest(b)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Box::leak(s.into_boxed_str())
    }

    /// Serves `body` at `/pkg.deb` on loopback.
    async fn serve(body: Vec<u8>) -> &'static str {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/pkg.deb", l.local_addr().unwrap());
        let app =
            axum::Router::new().route("/pkg.deb", axum::routing::get(move || async move { body }));
        tokio::spawn(async move { axum::serve(l, app).await });
        Box::leak(url.into_boxed_str())
    }

    #[tokio::test]
    async fn installs_checks_and_replaces() {
        let good = deb(&data_tar(|w| {
            std::fs::write(w.join("index.html"), "<html>").unwrap();
            std::fs::write(w.join("config.json"), "{}").unwrap();
            std::fs::write(w.join("assets/a.js"), "1").unwrap();
        }));
        let d = tempfile::tempdir().unwrap();
        let dest = d.path().join("jellyfin-web");
        let http = reqwest::Client::new();
        let url = serve(good.clone()).await;
        let pin = |sha256, max| Pin {
            url,
            sha256,
            max,
            version: "9.9",
        };

        // Wrong checksum, too large: nothing is written.
        let e = install(&http, &pin(sha(b"other"), 1 << 20), &dest)
            .await
            .unwrap_err();
        assert!(e.contains("checksum"), "{e}");
        let e = install(&http, &pin(sha(&good), 10), &dest)
            .await
            .unwrap_err();
        assert!(e.contains("larger"), "{e}");
        assert!(!dest.exists());

        install(&http, &pin(sha(&good), 1 << 20), &dest)
            .await
            .unwrap();
        assert!(dest.join("web/index.html").is_file());
        assert!(dest.join("web/assets/a.js").is_file());
        assert!(!dest.join("web/usr").exists() && !d.path().join("jellyfin-web.new").exists());
        let w = nocturne_gateway::web::find_in(None, &[], Some(&dest)).unwrap();
        assert_eq!(w.version.as_deref(), Some("9.9"));

        // A package with a link is refused and the installed copy stays.
        let bad = deb(&data_tar(|w| {
            std::fs::write(w.join("index.html"), "<html>").unwrap();
            std::os::unix::fs::symlink("/etc", w.join("etc")).unwrap();
        }));
        let url = serve(bad.clone()).await;
        let e = install(
            &http,
            &Pin {
                url,
                sha256: sha(&bad),
                max: 1 << 20,
                version: "x",
            },
            &dest,
        )
        .await
        .unwrap_err();
        assert!(e.contains("links"), "{e}");
        assert!(dest.join("web/assets/a.js").is_file());
    }
}
