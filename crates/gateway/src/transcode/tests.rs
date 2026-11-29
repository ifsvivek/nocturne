use super::*;

/// DeviceProfiles in `tests/fixtures/profiles/`: `web-chrome` recorded from jellyfin-web 10.11 in Chrome (headless) against the gateway; `android` and `swiftfin` written after the profile builders of Jellyfin Android (ExoPlayer) and Swiftfin (native player).
fn profile(name: &str) -> Value {
    let p =
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/profiles/{name}.json"));
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn want(name: &str) -> Want {
    Want {
        profile: profile(name),
        max_bitrate: Some(20_000_000),
        ..Default::default()
    }
}

fn video(codec: &str, profile: &str, depth: u32, transfer: &str) -> Stream {
    Stream {
        index: 0,
        kind: Kind::Video,
        codec: codec.into(),
        profile: profile.into(),
        level: Some(if codec == "hevc" { 120 } else { 40 }),
        width: 1920,
        height: 1080,
        bit_depth: depth,
        transfer: transfer.into(),
        fps: 24.0,
        bitrate: 8_000_000,
        ..Default::default()
    }
}

fn audio(index: u32, codec: &str, channels: u32) -> Stream {
    Stream {
        index,
        kind: Kind::Audio,
        codec: codec.into(),
        channels,
        bitrate: 384_000,
        default: index == 1,
        ..Default::default()
    }
}

fn sub(index: u32, codec: &str) -> Stream {
    Stream {
        index,
        kind: Kind::Subtitle,
        codec: codec.into(),
        language: Some("eng".into()),
        ..Default::default()
    }
}

fn media(container: &str, streams: Vec<Stream>) -> Media {
    Media {
        container: container.into(),
        duration: 600.0,
        bitrate: 8_500_000,
        size: 600 * 1_000_000,
        streams,
    }
}

#[test]
fn ffprobe_json_becomes_streams() {
    let v = json!({
        "format": {"duration": "20.000", "bit_rate": "1500000"},
        "streams": [
            {"index": 0, "codec_type": "video", "codec_name": "hevc", "profile": "Main 10", "level": 120, "width": 3840, "height": 2160,
             "pix_fmt": "yuv420p10le", "color_transfer": "smpte2084", "color_primaries": "bt2020", "avg_frame_rate": "24000/1001",
             "field_order": "progressive", "disposition": {"default": 1}},
            {"index": 1, "codec_type": "audio", "codec_name": "eac3", "channels": 6, "channel_layout": "5.1(side)", "sample_rate": "48000",
             "tags": {"language": "eng", "BPS": "640000"}, "disposition": {"default": 1}},
            {"index": 2, "codec_type": "subtitle", "codec_name": "hdmv_pgs_subtitle", "tags": {"language": "und"}, "disposition": {"forced": 1}},
            {"index": 3, "codec_type": "video", "codec_name": "mjpeg", "disposition": {"attached_pic": 1}},
            {"index": 4, "codec_type": "video", "codec_name": "hevc", "side_data_list": [{"side_data_type": "DOVI configuration record", "dv_bl_signal_compatibility_id": 1}]}
        ]
    });
    let m = parse_probe(&v, "mkv", 1000);
    assert_eq!((m.duration, m.bitrate), (20.0, 1_500_000));
    let s = &m.streams;
    assert_eq!((s[0].bit_depth, s[0].range_type()), (10, "HDR10"));
    assert!((s[0].fps - 23.976).abs() < 0.01);
    assert_eq!(
        (s[1].channels, s[1].bitrate, s[1].language.as_deref()),
        (6, 640_000, Some("eng"))
    );
    assert_eq!(
        (s[2].language.as_deref(), s[2].forced, s[2].jf_codec()),
        (None, true, "PGSSUB".into())
    );
    assert_eq!(s[3].kind, Kind::Other, "cover art is not a video track");
    assert_eq!(s[4].range_type(), "DOVIWithHDR10");
    let js = streams_json(&m);
    assert_eq!(js.len(), 4, "cover art is not listed");
    assert_eq!(js[0]["DisplayTitle"], "4K HEVC HDR10");
    assert_eq!(js[1]["DisplayTitle"], "English - EAC3 - 5.1 - Default");
    assert_eq!(js[2]["IsTextSubtitleStream"], false);
}

#[test]
fn chrome_direct_plays_what_it_can_and_transcodes_hevc_hdr() {
    let w = want("web-chrome");
    let ok = media(
        "mp4",
        vec![video("h264", "High", 8, "bt709"), audio(1, "aac", 2)],
    );
    let d = decide(&ok, &w, true);
    assert!(
        d.direct_play && d.direct_stream && d.plan.is_none(),
        "{:?}",
        d.reasons
    );

    let hevc = media(
        "mkv",
        vec![
            video("hevc", "Main 10", 10, "smpte2084"),
            audio(1, "eac3", 6),
        ],
    );
    let d = decide(&hevc, &w, true);
    assert!(!d.direct_play && !d.direct_stream);
    assert!(
        d.reasons.contains(&"VideoCodecNotSupported"),
        "{:?}",
        d.reasons
    );
    let p = d.plan.expect("a transcode");
    assert_eq!(p.video, VOut::H264, "Chrome's HLS profile has no HEVC");
    assert_eq!(p.seg, Seg::Mp4, "the first HLS video profile is fMP4");
    assert_eq!(p.audio, AOut::Aac);
    assert_eq!(p.channels, 2, "MaxAudioChannels 2");
    assert!(p.video_bitrate <= 20_000_000 - 192_000);
    assert_eq!(p.max_height, None, "8+ Mbit/s keeps 1080p");

    // Without ffmpeg: no transcode is offered.
    assert!(decide(&hevc, &w, false).plan.is_none());
}

#[test]
fn chrome_av1_hdr10_direct_plays_but_the_profile_or_level_can_say_no() {
    let w = want("web-chrome");
    let mut v = video("av1", "Main", 10, "smpte2084");
    v.level = Some(8);
    let m = media("mkv", vec![v.clone(), audio(1, "opus", 2)]);
    assert!(
        decide(&m, &w, true).direct_play,
        "Chrome lists AV1 HDR10 in Matroska"
    );
    v.level = Some(23);
    let m = media("mkv", vec![v, audio(1, "opus", 2)]);
    let d = decide(&m, &w, true);
    assert!(!d.direct_play);
    assert!(d.reasons.contains(&"VideoLevelNotSupported"));
    assert_eq!(
        d.plan.unwrap().video,
        VOut::H264,
        "the same level fails for a copy too"
    );
}

#[test]
fn second_audio_track_in_a_browser_means_a_transcode_with_that_track() {
    let mut w = want("web-chrome");
    w.audio = Some(2);
    let m = media(
        "mp4",
        vec![
            video("h264", "High", 8, ""),
            audio(1, "aac", 2),
            audio(2, "aac", 2),
        ],
    );
    let d = decide(&m, &w, true);
    assert!(
        d.reasons.contains(&"SecondaryAudioNotSupported"),
        "{:?}",
        d.reasons
    );
    let p = d.plan.unwrap();
    assert_eq!(p.audio_index, Some(2));
    assert_eq!(p.video, VOut::Copy, "H.264 SDR goes into fMP4 as it is");
    assert_eq!(d.audio, Some(2));
}

#[test]
fn image_subtitles_are_burned_in_for_the_browser() {
    let mut w = want("web-chrome");
    w.sub = Some(2);
    let m = media(
        "mp4",
        vec![
            video("h264", "High", 8, ""),
            audio(1, "aac", 2),
            sub(2, "hdmv_pgs_subtitle"),
        ],
    );
    let d = decide(&m, &w, true);
    assert!(d.reasons.contains(&"SubtitleCodecNotSupported"));
    let p = d.plan.unwrap();
    assert_eq!(p.burn_sub, Some(2));
    assert_eq!(p.video, VOut::H264, "burning in needs an encode");
    // A text subtitle never forces a transcode.
    w.sub = Some(3);
    let m = media(
        "mp4",
        vec![
            video("h264", "High", 8, ""),
            audio(1, "aac", 2),
            sub(3, "subrip"),
        ],
    );
    assert!(decide(&m, &w, true).direct_play);
}

#[test]
fn android_direct_plays_hevc_hdr_mkv_and_transcodes_av1_hdr_to_ts() {
    let w = want("android");
    let m = media(
        "mkv",
        vec![
            video("hevc", "Main 10", 10, "smpte2084"),
            audio(1, "eac3", 6),
            sub(2, "hdmv_pgs_subtitle"),
        ],
    );
    let d = decide(&m, &w, true);
    assert!(d.direct_play, "{:?}", d.reasons);
    let mut w2 = w.clone();
    w2.sub = Some(2);
    assert!(
        decide(&m, &w2, true).direct_play,
        "ExoPlayer renders PGS from the container"
    );

    let av1 = media(
        "mkv",
        vec![video("av1", "Main", 10, "smpte2084"), audio(1, "truehd", 8)],
    );
    let d = decide(&av1, &w, true);
    assert!(d.reasons.contains(&"VideoRangeTypeNotSupported"));
    assert!(d.reasons.contains(&"AudioCodecNotSupported"));
    let p = d.plan.unwrap();
    assert_eq!((p.seg, p.video), (Seg::Ts, VOut::H264));
    assert_eq!(p.audio, AOut::Aac);
    assert_eq!(p.channels, 6, "TrueHD 7.1 down to the profile's 6 channels");
}

#[test]
fn swiftfin_gets_a_remux_of_a_matroska_it_can_decode() {
    let w = want("swiftfin");
    let m = media(
        "mkv",
        vec![
            video("hevc", "Main 10", 10, "smpte2084"),
            audio(1, "eac3", 6),
        ],
    );
    let d = decide(&m, &w, true);
    assert_eq!(d.reasons, ["ContainerNotSupported"]);
    let p = d.plan.unwrap();
    assert_eq!(
        (p.video, p.audio, p.seg),
        (VOut::Copy, AOut::Copy, Seg::Mp4),
        "streams copied into fMP4"
    );
    assert_eq!(p.channels, 6);
    // Over the client's bitrate: encoded, at 720p for 3 Mbit/s.
    let mut w = w;
    w.max_bitrate = Some(3_000_000);
    let p = decide(&m, &w, true).plan.unwrap();
    assert_eq!(p.video, VOut::H264);
    assert_eq!((p.max_width, p.max_height), (Some(1280), Some(720)));
}

#[test]
fn no_profile_means_the_file_as_it_is() {
    let m = media("avi", vec![video("mpeg4", "", 8, ""), audio(1, "mp3", 2)]);
    let d = decide(&m, &Want::default(), true);
    assert!(d.direct_play && d.plan.is_none());
}

#[test]
fn webvtt_as_track_events() {
    let e = vtt_events(
        "WEBVTT\r\n\r\n00:01.000 --> 00:05.500\r\nline one\r\n\r\n2\r\n01:00:06.000 --> 01:00:12.000 align:start\r\nline two\r\nand three\r\n",
    );
    assert_eq!(e.len(), 2);
    assert_eq!(e[0]["Text"], "line one");
    assert_eq!(e[0]["StartPositionTicks"], 10_000_000);
    assert_eq!(e[0]["EndPositionTicks"], 55_000_000);
    assert_eq!(e[1]["Text"], "line two\nand three");
    assert_eq!(e[1]["StartPositionTicks"], 36_060_000_000i64);
}

#[test]
fn subtitle_delivery() {
    let web = profile("web-chrome");
    let swift = profile("swiftfin");
    assert_eq!(
        sub_method(&web, &sub(1, "subrip"), true),
        SubMethod::External
    );
    assert_eq!(sub_format(&web, &sub(1, "subrip")), "vtt");
    assert_eq!(
        sub_format(&web, &sub(1, "ass")),
        "ass",
        "styling kept where the client renders ASS"
    );
    assert_eq!(sub_format(&swift, &sub(1, "ass")), "vtt");
    assert_eq!(
        sub_method(&web, &sub(1, "hdmv_pgs_subtitle"), true),
        SubMethod::Encode
    );
    assert_eq!(
        sub_method(&profile("android"), &sub(1, "hdmv_pgs_subtitle"), true),
        SubMethod::Embed
    );
    assert_eq!(
        sub_method(&profile("android"), &sub(1, "hdmv_pgs_subtitle"), false),
        SubMethod::Encode
    );
}

#[test]
fn plan_round_trips_through_the_url_and_junk_is_refused() {
    let p = Plan {
        video: VOut::H264,
        audio: AOut::Eac3,
        audio_index: Some(2),
        burn_sub: Some(4),
        max_width: Some(1280),
        max_height: Some(720),
        video_bitrate: 3_000_000,
        audio_bitrate: 384_000,
        channels: 6,
        seg: Seg::Ts,
    };
    let q = Query::parse(Some(&format!("ApiKey=x&{}", qs(&p.pairs()))));
    assert_eq!(Plan::parse(&q), Some(p.clone()));
    let base = qs(&p.pairs());
    for bad in [
        base.replace("VideoCodec=h264", "VideoCodec=h264%3Brm"),
        base.replace("AudioCodec=eac3", "AudioCodec=-f"),
        base.replace("VideoBitrate=3000000", "VideoBitrate=1"),
        base.replace("MaxWidth=1280", "MaxWidth=99999"),
        base.replace("AudioStreamIndex=2", "AudioStreamIndex=-1"),
        base.replace("SegmentContainer=ts", "SegmentContainer=..%2F"),
        base.replace("&TranscodingMaxAudioChannels=6", ""),
    ] {
        assert_eq!(Plan::parse(&Query::parse(Some(&bad))), None, "{bad}");
    }
}

fn spec_args(m: &Media, plan: &Plan, hw: HwAccel, start: u32) -> Vec<String> {
    let s = Spec {
        input: Path::new("/media/Film -i x.mkv"),
        media: m,
        plan,
        hw,
        tonemap: Tonemap::Zscale,
        render_node: Some(Path::new("/dev/dri/renderD129")),
        start,
        dir: Path::new("/cache/100%/abcdef0123456789"),
        threads: 3,
    };
    args(&s)
        .into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

fn after<'a>(a: &'a [String], flag: &str) -> &'a str {
    &a[a.iter()
        .position(|x| x == flag)
        .unwrap_or_else(|| panic!("{flag} in {a:?}"))
        + 1]
}

#[test]
fn ffmpeg_arguments_for_an_hdr_seek_with_burn_in() {
    let m = media(
        "mkv",
        vec![
            video("hevc", "Main 10", 10, "smpte2084"),
            audio(1, "eac3", 6),
            audio(2, "ac3", 6),
            sub(3, "hdmv_pgs_subtitle"),
        ],
    );
    let plan = Plan {
        video: VOut::H264,
        audio: AOut::Aac,
        audio_index: Some(2),
        burn_sub: Some(3),
        max_width: Some(1280),
        max_height: Some(720),
        video_bitrate: 3_000_000,
        audio_bitrate: 192_000,
        channels: 2,
        seg: Seg::Mp4,
    };
    let a = spec_args(&m, &plan, HwAccel::None, 5);
    assert_eq!(after(&a, "-ss"), "30");
    // Threads are capped for decoding, filters and the encoder (ffmpeg used every CPU).
    assert_eq!(after(&a, "-filter_threads"), "3");
    assert_eq!(after(&a, "-threads"), "3");
    assert_eq!(a.iter().filter(|x| *x == "-threads").count(), 2, "{a:?}");
    assert!(Settings::default().threads() >= 2);
    let mine = Settings {
        threads: 5,
        ..Default::default()
    };
    assert_eq!(mine.threads(), 5);
    assert_eq!(
        after(&a, "-i"),
        "file:/media/Film -i x.mkv",
        "the path is one argument with a protocol prefix"
    );
    let fc = after(&a, "-filter_complex");
    assert!(fc.starts_with("[0:0]zscale=t=linear"), "tone-mapped: {fc}");
    assert!(
        fc.contains("[b][0:3]overlay")
            && fc.contains("scale=1280:720")
            && fc.ends_with("format=yuv420p[v]")
    );
    assert_eq!(after(&a, "-c:v"), "libx264");
    assert_eq!(after(&a, "-force_key_frames"), "expr:gte(t,30+n_forced*6)");
    let maps: Vec<&String> = a
        .iter()
        .zip(a.iter().skip(1))
        .filter(|(f, _)| *f == "-map")
        .map(|(_, v)| v)
        .collect();
    assert_eq!(maps, ["[v]", "0:2"], "the chosen audio track");
    assert_eq!((after(&a, "-c:a"), after(&a, "-ac")), ("aac", "2"));
    assert_eq!(after(&a, "-start_number"), "5");
    assert_eq!(after(&a, "-hls_fmp4_init_filename"), "init5.mp4");
    assert_eq!(
        after(&a, "-hls_segment_filename"),
        "/cache/100%%/abcdef0123456789/%d.mp4"
    );
    assert_eq!(a.last().unwrap(), "/cache/100%/abcdef0123456789/run5.m3u8");
}

#[test]
fn ffmpeg_arguments_for_a_copy_and_for_hardware() {
    let m = media(
        "mkv",
        vec![
            video("hevc", "Main 10", 10, "smpte2084"),
            audio(1, "eac3", 6),
        ],
    );
    let mut plan = Plan {
        video: VOut::Copy,
        audio: AOut::Copy,
        audio_index: None,
        burn_sub: None,
        max_width: None,
        max_height: None,
        video_bitrate: 20_000_000,
        audio_bitrate: 640_000,
        channels: 6,
        seg: Seg::Mp4,
    };
    let a = spec_args(&m, &plan, HwAccel::Vaapi, 0);
    assert!(
        !a.iter()
            .any(|x| x == "-ss" || x == "-vaapi_device" || x == "-vf"),
        "{a:?}"
    );
    assert_eq!(
        (after(&a, "-c:v"), after(&a, "-tag:v"), after(&a, "-c:a")),
        ("copy", "hvc1", "copy")
    );
    assert!(!a.iter().any(|x| x == "-ac"));
    plan.video = VOut::H264;
    plan.seg = Seg::Ts;
    let a = spec_args(&m, &plan, HwAccel::Vaapi, 0);
    assert_eq!(after(&a, "-vaapi_device"), "/dev/dri/renderD129");
    assert_eq!(after(&a, "-c:v"), "h264_vaapi");
    assert!(after(&a, "-vf").ends_with("format=nv12,hwupload"));
    assert_eq!(after(&a, "-hls_segment_type"), "mpegts");
    let a = spec_args(&m, &plan, HwAccel::Nvenc, 0);
    assert_eq!(after(&a, "-c:v"), "h264_nvenc");
    let sdr = media(
        "mkv",
        vec![video("h264", "High", 8, "bt709"), audio(1, "aac", 2)],
    );
    let a = spec_args(&sdr, &plan, HwAccel::None, 0);
    assert_eq!(
        after(&a, "-vf"),
        "format=yuv420p",
        "no tone mapping for SDR"
    );
}

#[test]
fn fit_keeps_aspect_and_even_sizes() {
    assert_eq!(fit(3840, 2160, None, Some(720)), (1280, 720));
    assert_eq!(fit(1920, 800, Some(1280), Some(720)), (1280, 534));
    assert_eq!(
        fit(640, 360, Some(1920), Some(1080)),
        (640, 360),
        "never upscaled"
    );
}

#[test]
fn sidecars_only_from_the_files_own_folder() {
    let d = tempfile::tempdir().unwrap();
    let movie = d.path().join("Film.mkv");
    std::fs::write(&movie, b"x").unwrap();
    for n in [
        "Film.srt",
        "Film.en.srt",
        "Film.eng.forced.ass",
        "Film.de.txt",
        "Filmx.srt",
        "Other.srt",
    ] {
        std::fs::write(d.path().join(n), b"1").unwrap();
    }
    let out = tempfile::tempdir().unwrap();
    std::fs::write(out.path().join("secret.srt"), b"1").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(out.path().join("secret.srt"), d.path().join("Film.fr.srt"))
        .unwrap();
    let got: Vec<(String, Option<String>, bool)> = sidecars(&movie)
        .into_iter()
        .map(|(p, l, f)| (p.file_name().unwrap().to_string_lossy().into_owned(), l, f))
        .collect();
    assert_eq!(
        got,
        [
            ("Film.en.srt".to_string(), Some("en".to_string()), false),
            ("Film.eng.forced.ass".into(), Some("eng".into()), true),
            ("Film.srt".into(), None, false),
        ]
    );
}

#[test]
fn want_reads_query_and_body() {
    let q = Query::parse(Some(
        "AudioStreamIndex=2&SubtitleStreamIndex=-1&EnableDirectPlay=false&MaxStreamingBitrate=4000000",
    ));
    let w = Want::from_request(
        &q,
        &json!({"DeviceProfile": {"Name": "x"}, "AudioStreamIndex": 1, "MaxAudioChannels": 6}),
    );
    assert_eq!(
        (w.audio, w.sub, w.direct_play, w.direct_stream),
        (Some(2), None, false, true)
    );
    assert_eq!((w.max_bitrate, w.max_channels), (Some(4_000_000), Some(6)));
    assert_eq!(w.profile["Name"], "x");
}
