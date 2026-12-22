//! A film with several versions and one in parts, as the gateway shows them.
use nocturne_core::source::SourceId;
use nocturne_gateway::idmap::IdMap;
use nocturne_gateway::local_dto::{Ctx, Filter, item_id, member_dto, query};
use nocturne_gateway::rewrite::Aliases;
use nocturne_local::{Kind, Library};

#[test]
fn versions_are_media_sources_and_parts_are_counted() {
    let t = tempfile::tempdir().unwrap();
    let media = t.path().join("media");
    for f in [
        "Heat (1995)/Heat (1995) - 1080p.mkv",
        "Heat (1995)/Heat (1995) - 4K.mkv",
        "Heat (1995)/Heat (1995)-trailer.mkv",
        "Ran (1985)/Ran (1985) - cd1.avi",
        "Ran (1985)/Ran (1985) - cd2.avi",
        "Daily/Daily - 2024-03-18.mkv",
    ] {
        let p = media.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, f).unwrap();
    }
    let mut lib = Library::open(t.path().join("data")).unwrap();
    lib.scan(&[media], &std::sync::atomic::AtomicBool::new(false), |_| {})
        .unwrap();
    let (ids, alias) = (IdMap::in_memory(), Aliases::default());
    let c = Ctx {
        ids: &ids,
        alias: &alias,
        server_id: "s",
        src: SourceId(1),
    };
    let f = Filter {
        types: vec!["movie".into()],
        recursive: true,
        ..Default::default()
    };
    assert_eq!(query(&lib, &f, &c).len(), 2, "one item per film");

    let movies = lib.items(Kind::Movie);
    let dto = |i: usize| member_dto(&lib, &item_id(SourceId(1), movies[i].id), &c, true).unwrap();
    let heat = dto(0);
    let s = heat["MediaSources"].as_array().unwrap();
    assert_eq!(s.len(), 2);
    assert_eq!(
        (&s[0]["Name"], &s[1]["Name"]),
        (&"4K".into(), &"1080p".into())
    );
    assert_eq!(s[0]["Id"], heat["Id"], "the best version is the item's own");
    assert_ne!(s[0]["Id"], s[1]["Id"]);
    for k in [
        "Container",
        "Protocol",
        "MediaStreams",
        "SupportsDirectPlay",
    ] {
        assert!(!s[1][k].is_null(), "{k}");
    }
    assert!(heat.get("PartCount").is_none());

    let ran = dto(1);
    assert_eq!(ran["PartCount"], 2);
    assert_eq!(ran["MediaSources"].as_array().unwrap().len(), 1);

    let ep = lib.items(Kind::Episode).remove(0);
    let ep = member_dto(&lib, &item_id(SourceId(1), ep.id), &c, true).unwrap();
    assert!(
        ep["PremiereDate"]
            .as_str()
            .unwrap()
            .starts_with("2024-03-18")
    );
    assert_eq!(
        (&ep["ParentIndexNumber"], &ep["IndexNumber"]),
        (&2024.into(), &318.into())
    );
}
