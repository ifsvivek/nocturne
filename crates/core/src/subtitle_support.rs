//! Whether the player took the audio or subtitle track it was asked for. Everything plays directly, so a format this device cannot decode is said, not converted.
//! mpv deselects a track whose decoder does not open; that is what is looked at here, so there is no format list to keep.
use crate::video::{Track, TrackKind};
use std::time::Duration;

pub const SUBTITLE: &str = "This subtitle version is not supported on this device";
pub const AUDIO: &str = "This audio format is not supported on this device";

/// The external player reports its tracks asynchronously: give it this long before believing them.
pub const SETTLE: Duration = Duration::from_millis(1000);

/// What to tell the viewer about a choice made `SETTLE` ago: track `id` of `kind`, or any track of that kind (`None`: the player's own pick). `None`: it is shown or heard, or the file has no such track (any more).
pub fn problem(tracks: &[Track], kind: TrackKind, id: Option<i64>) -> Option<&'static str> {
    let mut asked = tracks
        .iter()
        .filter(|t| t.kind == kind && id.is_none_or(|i| i == t.id))
        .peekable();
    asked.peek()?;
    if asked.any(|t| t.selected || t.secondary) {
        return None;
    }
    Some(match kind {
        TrackKind::Audio => AUDIO,
        TrackKind::Sub => SUBTITLE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::parse_tracks;
    use serde_json::json;

    #[test]
    fn a_track_the_player_dropped_is_a_problem() {
        let mut t = parse_tracks(&json!([
            {"id": 1, "type": "audio", "codec": "ac4"},
            {"id": 1, "type": "sub", "codec": "subrip", "selected": true},
            {"id": 2, "type": "sub", "codec": "arib_caption"},
        ]));
        assert_eq!(problem(&t, TrackKind::Sub, Some(1)), None);
        assert_eq!(problem(&t, TrackKind::Sub, Some(2)), Some(SUBTITLE));
        assert_eq!(problem(&t, TrackKind::Sub, Some(9)), None, "gone");
        assert_eq!(problem(&t, TrackKind::Audio, Some(1)), Some(AUDIO));
        assert_eq!(problem(&t, TrackKind::Audio, None), Some(AUDIO));
        assert_eq!(problem(&[], TrackKind::Audio, None), None, "a silent film");
        t[2].secondary = true;
        assert_eq!(problem(&t, TrackKind::Sub, Some(2)), None);
    }
}
