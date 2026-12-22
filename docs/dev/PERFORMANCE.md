# Performance at scale

Target: a library of 20,000 titles and 100,000 or more files must stay fast on a modest NAS or spinning-disk box. This page records the measurements, what was slow, what was changed and how to measure again.

## The fixture and how to measure

`crates/local/tests/support/scale.rs` generates a tree of empty files with realistic names (no title is real): 8,000 films (`Movies/Name (1999)/Name (1999) 1080p BluRay.mkv`) and 1,500 shows of 8 seasons of 12 episodes (`Shows/The Show/Season 03/The Show - S03E05 - Chapter 5.mkv`), 152,000 files in all. Empty files are enough: the scanner opens a file only to hash it, and ffprobe is skipped for empty files. `NOCTURNE_SCALE=full|tenth|small` picks the size (`small`, about 3,000 files, is the default).

```sh
# on the build server, never on a laptop: the fixture is large, put it on disk, not in a RAM disk
export TMPDIR=$HOME/nocturne-ci/scale-tmp NOCTURNE_TEST_TMP=$HOME/nocturne-ci/scale-tmp NOCTURNE_SCALE=full
cargo test -p nocturne-local  --release --test scale big_library -- --ignored --nocapture
cargo test -p nocturne-server --release --test scale big_server  -- --ignored --nocapture
```

Each step prints one `SCALE <step> <ms>` line, and the last line is the peak resident memory of the test process (`VmHWM`). The same tests run with the `small` fixture in the normal gate (`small_library_stays_fast`, `small_server_library_stays_fast`), with generous bounds that only a quadratic step, or a rewrite of the index per file, would break.

Numbers below: `server2` (24 threads, the build server), release profile, warm page cache, fixture on disk. A spinning disk with a cold cache is slower for every step that touches the disk (the walk, hashing new files); the steps that do not (everything after the open) are CPU only.

## Before and after, 152,000 files (8,000 films, 1,500 shows)

Local library (`nocturne-local`):

| Step | Before | After |
|---|---|---|
| Cold scan | 5.9 s | 4.3 s |
| `index.json` on disk | 159.7 MiB (pretty JSON) | 69.6 MiB (compact, no `null` fields) |
| Open the index | 1.66 s | 0.61 s |
| Rescan, nothing changed | 4.5 s (and the whole index written again) | 2.7 s (index not written) |
| Rescan, 50 files added | 4.7 s | 3.1 s (about 0.35 s of it is the index write) |
| `tree_signature` (the cheap change check) | 374 ms | 115 ms |
| `items(Movie)` (one pass over all views) | 4.1 s | 0.15 s |
| `series()` | 3.8 s | 0.22 s |
| `season_rows()` | 3.9 s | 0.27 s |
| `search("the")` | 5.4 s | 0.28 s |
| `recently_added(30)` | 5.8 s | 0.16 s |
| `libraries()` | 5.6 s | 0.10 s |
| `episodes(show, season)` | 5.8 s | 0.18 s |
| `thumb_jobs()` | 80 s | 0.42 s |
| Peak resident memory of the run | 1347 MiB | 584 MiB |

Library manager (`nocturne-server`, a tenth of the fixture, 15,200 files, because the old code could not finish the full one in a day):

| Step | Before (tenth) | After (tenth) | After (full) |
|---|---|---|---|
| Cold scan of 800 films (new titles) | 44.9 s | 2.0 s | 83.7 s for 8,000 |
| Cold scan of 150 / 1,500 shows | 818 s | 1.1 s | 26.9 s |
| Rescan with 50 new films | 45.3 s | 0.26 s | 1.6 s |
| Change check (`needs_scan`, the 10-minute and the 30-second checks) | 12 ms | 5 ms | 56 ms |
| `GET /library/titles` (all titles, as before) | 22 ms | 4 ms | 51 ms (was 156 to 226 ms) |
| `GET /library/titles?limit=60&sort=name` | not possible | 4.5 ms | 54 ms |
| A show's page (its units) | 21 ms | 3 ms | 36 ms |
| Peak resident memory of the run | 523 MiB | 102 MiB | 788 MiB |

Timings of a cold scan vary with the load of the machine (the same tenth-size scan of 800 films took 2.0 s and 5.9 s on two runs). The full-size "before" of the library manager was never measured to the end: the cost grew with the square of the number of titles (800 titles took 45 s, 150 shows 818 s), so the full fixture would have taken hours.

## What was slow and what changed

- **Listing views walked the show list per episode.** `make_view` looked the show folder up with a linear search through `Index::shows` for every episode: 152,000 times 1,500 comparisons for every query. Now a map (`Groups::show_idx`, built with the other derived data) answers it. Every query that builds views (`items`, `series`, `search`, `libraries`, `recently_added`, ...) went from seconds to 0.1 to 0.3 s.
- **`thumb_jobs` filtered all episodes once per show** (1,500 times 152,000, with a `fold` each time). It now reads the grouped episodes of `series_parts` once.
- **The server's `group` asked for the episodes of every season of every show separately**, each ask building every view of the library. `Library::series_episodes` gives every series with its episodes in one pass; the same for the artwork map of a title page.
- **The match phase of a scan read all titles for every folder** and `add_title` read them again, and `Engine::count` ran once per new title with a quadratic lookup over all units. A scan now loads the titles once into maps by id, provider id and name (`scan::Titles`), a new title keeps its units in memory, `add_title_with(scan = true)` skips the "already known" read and the counters, and `merge_same` groups by name instead of comparing every pair.
- **Units of one title** were found by deserialising every unit (`units_of`). Now one pass over the stored bytes reads only the `title` field and parses just the matching records; the list's unit counts use the same pass (`Engine::unit_counts`, no parsing at all).
- **Database commits.** Every `put` was a commit with an fsync, several per new title. A scan now writes with `Db::put_all_lazy` (redb `Durability::None`): safe against a crash of the program, flushed by the scan's last ordinary write. Power loss in the middle of a scan loses the rest of that scan's work, which the next scan redoes.
- **The index.** It is written as compact JSON with the `null`, empty and default fields left out (older files, with those fields, load as before; the format version stays 1), read straight into the structures (no `serde_json::Value` copy of the whole file in memory), and written only when a scan changed something (`ScanReport::changed`). `purge` uses a set, `online_reconcile` finds an item by binary search instead of a walk per online entry.
- **Change checks.** `tree_signature` asked the disk about every file to learn whether it is a folder; it now uses the type that `readdir` already returns and stats only folders (and links). The scan's walk stats files relative to the open folder. The 30-second watcher and the 10-minute check cost 115 ms of one core per run at this size (0.4 % of a core at 30 s), they stat 21,500 folders and no file.
- **Sizes** come from the index instead of a `stat` per file at the end of every scan.
- **ffprobe** no longer blocks the scan. It starts after the scan, one file at a time, and writes its results into the index in batches (at most once a minute and at the end, under the scan lock, into the index as it is then on disk). Empty files are never probed (they were tried again by every scan), and the probes were found with a linear search per file plus a save every 50 files. When something was probed the change signature is forgotten, so the next check scans again and the files get the quality that their picture height says (`assign` now also updates a found file's quality).
- **Dashboard.** The Library page asked for every title and drew every poster card at once. It now asks `GET /library/titles?limit=96&offset=...&sort=...&q=...&show=...&kind=...` (the server filters and sorts; `x-total-count` has the total) and draws the next page when the end comes within 900 px of the screen; the filter box waits 250 ms; scan events refresh the list at most every two seconds. A poster far off screen is dropped again (2,500 px margin) and the picture cache is bounded (400 entries; each entry is a `data:` URL). Cards use `content-visibility: auto`. Home asks for the newest 120 titles and the 60 that lack something, plus `compact=true` (id, kind, name, year) for the names the activity lines look up. The history page and the command palette use `compact=true` too.

Dashboard numbers for 20,000 titles, from the measured payload and the card markup (the browser was not run): the list of every title is 240 bytes of JSON per title (measured: 1,000 titles are 234 KiB), so 4.7 MB, and 20,000 poster cards of about 8 DOM nodes (160,000 nodes) with 20,000 observers were built before the page showed anything. Now the first paint is one request of 96 titles (22 KiB measured), about 800 nodes, and each further screenful is 96 titles and about 800 nodes; the browser holds only what was scrolled to, and only the pictures near the screen. Pictures are fetched one request per poster either way, but only for the cards near the viewport.

## Still open (measured, not changed)

- **Index write.** About 0.35 s per write at 152,000 files (about 0.25 s at 100,000), over the 200 ms target. It happens only when a scan changed something, so a quiet library never writes, but an import that arrives every few minutes rewrites 70 MiB. The next step is an append-only journal next to `index.json` (changed items and removed ids, folded into the file when the journal passes a few MiB, at open, or by a scan that changes more than a fraction of the items). Not done: the scan, the probe batches and `purge` would each have to say which items they touched.
- **Cold scan of new titles**: 84 s for 8,000 new films and 27 s for 1,500 shows (about 10 ms and 18 ms each, after the first the same per title); the remaining cost is per-title database transactions and was 2.5 ms per title at a tenth of the size, so something still grows with the number of titles (probably the cost of non-durable redb commits piling up). It happens once, at the first import.
- **Hashing new files**: a new file is opened and its first and last 64 KiB hashed (to recognise a moved file). On a spinning disk that is a seek or two per file, an estimated 15 to 30 minutes for 100,000 new files on a first scan (not measured: the fixture files are empty). Skipping the hash when nothing vanished would avoid it but loses the "a copy replaced the original" case; a lazy hash of the files that are about to vanish is the safe form.
- **The walk is one thread**, on purpose: one folder at a time is the access pattern a spinning disk likes. A bounded pool (at most 4) would help network shares and SSDs; it is not worth the seek storm on an HDD.
- **Memory of the library**: about 4 KB per file with the index in memory (584 MiB for 152,000 files, 788 MiB for the server test with both libraries and the database). Each item keeps its own copy of the root path and of the show name; sharing them (`Arc<str>`) would roughly halve it and changes the public `Item`.
- **Race of the scan's title cache**: `Have` loads the titles once; a title added by a request while the scan runs is not seen by it (before, every folder read the titles again). The title would be added twice only if the same folder is matched by a request and found by the scan within one scan; the "already monitored" check of the request path still stops the second add by that route.
