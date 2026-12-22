//! Kodi `.nfo` reader: a small tag scanner, enough for movie / tvshow / season / episodedetails files.
//! Entities other than the five XML ones and numeric references stay as written, and `<!DOCTYPE>` is never read, so there is no entity expansion.
//! ponytail: not a full XML parser (no same-name nesting, no namespaces); swap for quick-xml if real files need it.

use crate::{CastMember, Collection, Meta, NfoRating, ProviderIds};
use regex::Regex;
use std::sync::LazyLock;

const MAX_CAST: usize = 200;

struct Span<'a> {
    start: usize,
    end: usize,
    attrs: &'a str,
    body: &'a str,
}

/// All `<name ...>body</name>` occurrences.
fn spans<'a>(xml: &'a str, name: &str) -> Vec<Span<'a>> {
    let (open, close) = (format!("<{name}"), format!("</{name}>"));
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(i) = xml[pos..].find(&open) {
        let start = pos + i;
        let s = start + open.len();
        if !matches!(
            xml.as_bytes().get(s),
            Some(b'>' | b' ' | b'/' | b'\t' | b'\n' | b'\r')
        ) {
            pos = s;
            continue;
        }
        let Some(gt) = xml[s..].find('>') else { break };
        let attrs = &xml[s..s + gt];
        let body = s + gt + 1;
        if attrs.ends_with('/') {
            pos = body;
            continue;
        }
        let Some(e) = xml[body..].find(&close) else {
            break;
        };
        let end = body + e + close.len();
        out.push(Span {
            start,
            end,
            attrs: attrs.trim(),
            body: &xml[body..body + e],
        });
        pos = end;
    }
    out
}

/// All `<name ...>body</name>` occurrences as (attributes, raw body).
fn tags<'a>(xml: &'a str, name: &str) -> Vec<(&'a str, &'a str)> {
    spans(xml, name)
        .into_iter()
        .map(|s| (s.attrs, s.body))
        .collect()
}

/// `xml` without the blocks named in `names` (their children would otherwise shadow the top-level tags).
fn strip(xml: &str, names: &[&str]) -> String {
    let mut cur = xml.to_string();
    for n in names {
        let mut out = String::with_capacity(cur.len());
        let mut at = 0;
        for s in spans(&cur, n) {
            out.push_str(&cur[at..s.start]);
            at = s.end;
        }
        out.push_str(&cur[at..]);
        cur = out;
    }
    cur
}

fn text(raw: &str) -> String {
    static ENT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"&(#x?[0-9a-fA-F]+|[a-z]+);").unwrap());
    let t = raw.trim();
    let t = t
        .strip_prefix("<![CDATA[")
        .and_then(|t| t.strip_suffix("]]>"))
        .map(|c| c.to_string())
        .unwrap_or_else(|| {
            ENT.replace_all(t, |c: &regex::Captures| match &c[1] {
                "lt" => "<".into(),
                "gt" => ">".into(),
                "quot" => "\"".into(),
                "apos" => "'".into(),
                "amp" => "&".into(),
                "nbsp" => " ".into(),
                n => n
                    .strip_prefix("#x")
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| n.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32)
                    .map(String::from)
                    .unwrap_or_else(|| c[0].to_string()),
            })
            .into_owned()
        });
    t.trim().to_string()
}

/// Running text: entities decoded, HTML formatting dropped, paragraphs kept (`<br>`, `</p>`).
/// Only known HTML tags go, so a literal `<chases>` in a plot survives.
fn prose(raw: &str) -> String {
    static BR: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)<br\s*/?>|</(?:div|li)\s*>").unwrap());
    static P: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</p\s*>").unwrap());
    static TAG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)</?(?:p|b|i|u|em|strong|a|span|div|ul|ol|li|font|h[1-6]|br|center|small|big)\b[^>]*>")
            .unwrap()
    });
    static GAPS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[ \t]*\n(?:[ \t]*\n){2,}").unwrap());
    let t = text(raw);
    let t = BR.replace_all(&t, "\n");
    let t = P.replace_all(&t, "\n\n");
    let t = TAG.replace_all(&t, "");
    GAPS.replace_all(&t, "\n\n").trim().to_string()
}

fn first(xml: &str, name: &str) -> Option<String> {
    tags(xml, name)
        .into_iter()
        .map(|(_, b)| text(b))
        .find(|t| !t.is_empty())
}

fn first_prose(xml: &str, name: &str) -> Option<String> {
    tags(xml, name)
        .into_iter()
        .map(|(_, b)| prose(b))
        .find(|t| !t.is_empty())
}

/// Every non-empty occurrence, each split at " / " (old Kodi wrote one tag holding a list), without repeats.
fn list(xml: &str, names: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in names {
        for (_, b) in tags(xml, n) {
            for v in text(b).split(" / ") {
                let v = v.trim();
                if !v.is_empty() && !out.iter().any(|o| o == v) {
                    out.push(v.to_string());
                }
            }
        }
    }
    out
}

fn leading_num<T: std::str::FromStr>(s: &str) -> Option<T> {
    let end = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(s.len());
    s[..end].parse().ok()
}

/// "1,234" -> 1234
fn count(s: &str) -> Option<u32> {
    let d: String = s.chars().filter(char::is_ascii_digit).collect();
    d.parse().ok()
}

fn attr<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    [('"', '"'), ('\'', '\'')].iter().find_map(|(q, _)| {
        let pat = format!("{key}={q}");
        let mut from = 0;
        while let Some(i) = attrs[from..].find(&pat) {
            let at = from + i;
            if at == 0 || attrs.as_bytes()[at - 1].is_ascii_whitespace() {
                return attrs[at + pat.len()..].split(*q).next();
            }
            from = at + pat.len();
        }
        None
    })
}

/// Normalise to `YYYY`, `YYYY-MM` or `YYYY-MM-DD` (a time, `/` or `.` separators and a year alone are tolerated; `0000-00-00` is nothing).
fn iso_date(s: &str) -> Option<String> {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(\d{4})(?:[-/.](\d{1,2})(?:[-/.](\d{1,2}))?)?(?:[T ].*)?$").unwrap()
    });
    let c = RE.captures(s.trim())?;
    let y: u16 = c[1].parse().ok().filter(|y| *y > 0)?;
    let part = |i, max| {
        c.get(i)
            .and_then(|m| m.as_str().parse::<u8>().ok())
            .filter(|v| (1..=max).contains(v))
    };
    Some(match (part(2, 12), part(3, 31)) {
        (Some(m), Some(d)) => format!("{y:04}-{m:02}-{d:02}"),
        (Some(m), None) => format!("{y:04}-{m:02}"),
        _ => format!("{y:04}"),
    })
}

/// "92", "92 min", "1h 32m" -> minutes; 0 is nothing.
fn minutes(s: &str) -> Option<u32> {
    static H: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(\d+)\s*h").unwrap());
    static M: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(\d+)\s*m").unwrap());
    let n = |r: &Regex| r.captures(s).and_then(|c| c[1].parse::<u32>().ok());
    let v = match n(&H) {
        Some(h) => h * 60 + n(&M).unwrap_or(0),
        None => leading_num::<f32>(s)? as u32,
    };
    (v > 0).then_some(v)
}

pub fn parse(xml: &str) -> Meta {
    let xml = xml.trim_start_matches('\u{feff}');
    // The top-level tags, without what nests the same names (cast, collection, ratings, stream info).
    let flat = strip(
        xml,
        &[
            "actor",
            "set",
            "ratings",
            "fileinfo",
            "resume",
            "namedseason",
        ],
    );
    let f = |n: &str| first(&flat, n);
    let date = |names: &[&str]| names.iter().find_map(|n| f(n)).and_then(|d| iso_date(&d));
    let premiered = date(&["premiered", "releasedate"]);
    let aired = date(&["aired"]);
    let year = f("year")
        .and_then(|y| leading_num::<u16>(&y))
        .filter(|y| *y > 0)
        .or_else(|| {
            premiered
                .as_ref()
                .or(aired.as_ref())
                .and_then(|d| d[..4].parse().ok())
        });

    let mut rating = None;
    let (mut critic, mut votes, mut ratings) = (None, None, Vec::new());
    for (attrs, body) in tags(xml, "rating") {
        let v = first(body, "value").unwrap_or_else(|| text(body));
        let Some(value) = leading_num::<f32>(&v) else {
            continue;
        };
        let max = attr(attrs, "max")
            .and_then(leading_num::<f32>)
            .filter(|m| *m > 0.0)
            .unwrap_or(10.0);
        let source = attr(attrs, "name").unwrap_or("default").to_lowercase();
        let n = first(body, "votes")
            .or_else(|| f("votes"))
            .and_then(|v| count(&v));
        let on = |scale: f32| {
            if max == scale {
                value
            } else {
                value * scale / max
            }
        };
        let is_critic = ["tomato", "metacritic", "critic"]
            .iter()
            .any(|k| source.contains(k));
        if is_critic {
            critic = critic.or(Some(on(100.0)));
        } else if rating.is_none() || attr(attrs, "default") == Some("true") {
            (rating, votes) = (Some(on(10.0)), n);
        }
        ratings.push(NfoRating {
            source,
            value,
            max,
            votes: n,
        });
    }
    let critic_rating = f("criticrating")
        .and_then(|c| leading_num::<f32>(&c))
        .or(critic);

    let mut ids = ProviderIds::default();
    let mut extra_ids = std::collections::BTreeMap::new();
    let mut put = |kind: &str, v: String| {
        if v.is_empty() {
            return;
        }
        match kind {
            "imdb" => ids.imdb.get_or_insert(v),
            "tmdb" => ids.tmdb.get_or_insert(v),
            "tvdb" => ids.tvdb.get_or_insert(v),
            k => extra_ids.entry(k.to_string()).or_insert(v),
        };
    };
    for (attrs, body) in tags(xml, "uniqueid") {
        let v = text(body);
        match attr(attrs, "type").map(str::to_lowercase) {
            Some(t) if !t.is_empty() => put(&t, v),
            _ if v.starts_with("tt") => put("imdb", v),
            _ => {}
        }
    }
    for (kind, names) in [
        ("imdb", &["imdbid", "imdb_id"][..]),
        ("tmdb", &["tmdbid", "tmdb_id"]),
        ("tvdb", &["tvdbid", "tvdb_id"]),
        ("tvmaze", &["tvmazeid"]),
    ] {
        if let Some(v) = names.iter().find_map(|n| f(n)) {
            put(kind, v);
        }
    }
    if let Some(id) = f("id") {
        if id.starts_with("tt") {
            put("imdb", id);
        } else if xml.contains("<tvshow") && id.bytes().all(|b| b.is_ascii_digit()) {
            put("tvdb", id);
        }
    }
    // A bare URL (`https://www.imdb.com/title/tt1234567/`) is a valid nfo too.
    static URL_IMDB: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"imdb\.com/title/(tt\d+)").unwrap());
    static URL_TMDB: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"themoviedb\.org/(?:movie|tv)/(\d+)").unwrap());
    if let Some(c) = URL_IMDB.captures(xml) {
        put("imdb", c[1].to_string());
    }
    if let Some(c) = URL_TMDB.captures(xml) {
        put("tmdb", c[1].to_string());
    }

    let mut cast: Vec<CastMember> = spans(xml, "actor")
        .into_iter()
        .take(MAX_CAST)
        .enumerate()
        .filter_map(|(i, a)| {
            Some(CastMember {
                name: first(a.body, "name")?,
                role: Some(list(a.body, &["role"]).join(" / ")).filter(|r| !r.is_empty()),
                order: first(a.body, "order")
                    .and_then(|o| leading_num(&o))
                    .unwrap_or(i as u32),
                thumb: first(a.body, "thumb"),
                image: None,
            })
        })
        .collect();
    cast.sort_by_key(|c| c.order);

    let collection = spans(xml, "set").into_iter().find_map(|s| {
        let name = first(s.body, "name").or_else(|| {
            let t = text(s.body);
            (!t.is_empty() && !t.contains('<')).then_some(t)
        })?;
        Some(Collection {
            name,
            overview: first_prose(s.body, "overview"),
            number: f("collectionnumber").and_then(|n| leading_num(&n)),
        })
    });

    let runtime_min = f("runtime").and_then(|r| minutes(&r)).or_else(|| {
        first(xml, "durationinseconds")
            .and_then(|s| leading_num::<f32>(&s))
            .map(|s| (s / 60.0).round() as u32)
            .filter(|m| *m > 0)
    });
    let num = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| f(n).and_then(|v| leading_num::<u32>(&v)))
    };
    let plain = |n: &str| first_prose(&flat, n);
    Meta {
        title: f("title"),
        year,
        plot: plain("plot")
            .or_else(|| plain("outline"))
            .or_else(|| plain("overview")),
        genres: list(&flat, &["genre"]),
        runtime_min,
        rating,
        ids,
        official_rating: ["mpaa", "certification", "contentrating"]
            .iter()
            .find_map(|t| f(t))
            .and_then(|r| certification(&r)),
        original_title: f("originaltitle"),
        sort_title: f("sorttitle"),
        tagline: plain("tagline"),
        outline: plain("outline"),
        premiered,
        aired,
        end_date: date(&["enddate", "ended"]),
        status: f("status"),
        directors: list(&flat, &["director"]),
        writers: list(&flat, &["credits", "writer"]),
        studios: list(&flat, &["studio"]),
        networks: list(&flat, &["network"]),
        tags: list(&flat, &["tag"]),
        cast,
        collection,
        extra_ids,
        ratings,
        critic_rating,
        votes,
        season: num(&["season", "seasonnumber"]),
        episode: num(&["episode"]),
        display_season: num(&["displayseason"]),
        display_episode: num(&["displayepisode"]),
    }
}

/// Kodi writes "Rated PG-13", "US:PG-13" or "US:PG-13 / GB:12A" (also `|`-separated): the US entry if there is one, else the first, bare.
fn certification(r: &str) -> Option<String> {
    let parts: Vec<&str> = r
        .split(['|'])
        .flat_map(|p| p.split(" / "))
        .map(str::trim)
        .collect();
    let pick = parts
        .iter()
        .find(|p| p.to_lowercase().starts_with("us:") || p.to_lowercase().starts_with("usa:"))
        .or(parts.first())?;
    let r = pick.rsplit(':').next()?.trim();
    let r = r.strip_prefix("Rated ").unwrap_or(r).trim();
    (!r.is_empty()).then(|| r.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movie_nfo() {
        let m = parse(
            r#"<?xml version="1.0"?>
            <movie><title>Tom &amp; Jerry</title><year>1992</year>
            <plot><![CDATA[Cat <chases> mouse.]]></plot>
            <genre>Animation</genre><genre>Comedy</genre><runtime>92 min</runtime>
            <ratings><rating name="imdb" max="10"><value>7.5</value><votes>10</votes></rating></ratings>
            <uniqueid type="imdb" default="true">tt0104940</uniqueid><uniqueid type="tmdb">123</uniqueid>
            </movie>"#,
        );
        assert_eq!(m.title.as_deref(), Some("Tom & Jerry"));
        assert_eq!(m.year, Some(1992));
        assert_eq!(m.plot.as_deref(), Some("Cat <chases> mouse."));
        assert_eq!(m.genres, ["Animation", "Comedy"]);
        assert_eq!(m.runtime_min, Some(92));
        assert_eq!(m.rating, Some(7.5));
        assert_eq!(m.ids.imdb.as_deref(), Some("tt0104940"));
        assert_eq!(m.ids.tmdb.as_deref(), Some("123"));
        assert_eq!(m.official_rating, None);
    }

    #[test]
    fn age_ratings() {
        for (xml, want) in [
            ("<movie><mpaa>Rated PG-13</mpaa></movie>", Some("PG-13")),
            ("<movie><mpaa>US:R</mpaa></movie>", Some("R")),
            (
                "<movie><certification>US:PG / GB:12A</certification></movie>",
                Some("PG"),
            ),
            ("<tvshow><mpaa>TV-MA</mpaa></tvshow>", Some("TV-MA")),
            ("<movie><mpaa></mpaa></movie>", None),
            (
                "<movie><mpaa>DE:FSK 12 | US:PG-13</mpaa></movie>",
                Some("PG-13"),
            ),
            ("<movie><mpaa>GB:15 / DE:FSK 16</mpaa></movie>", Some("15")),
        ] {
            assert_eq!(parse(xml).official_rating.as_deref(), want, "{xml}");
        }
    }

    #[test]
    fn legacy_tags_and_premiered() {
        let m = parse(
            "<tvshow><title>Show</title><premiered>2008-01-20</premiered><rating>8.1</rating>\
             <id>tt0903747</id><tvdbid>81189</tvdbid><empty/></tvshow>",
        );
        assert_eq!(m.year, Some(2008));
        assert_eq!(m.rating, Some(8.1));
        assert_eq!(m.ids.imdb.as_deref(), Some("tt0903747"));
        assert_eq!(m.ids.tvdb.as_deref(), Some("81189"));
    }

    const RICH: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<movie>
  <title>Heat</title><originaltitle>Heat (1995)</originaltitle><sorttitle>Heat 01</sorttitle>
  <tagline>A Los Angeles crime saga</tagline>
  <outline>Short.</outline>
  <plot>First paragraph.&lt;br&gt;&lt;br&gt;Second &lt;b&gt;bold&lt;/b&gt; one &amp; more.</plot>
  <premiered>1995/12/15</premiered><runtime>1h 50m</runtime>
  <mpaa>US:R / GB:18</mpaa>
  <ratings>
    <rating name="imdb" max="10" default="true"><value>8.3</value><votes>1,234,567</votes></rating>
    <rating name="rottentomatoes" max="100"><value>87</value></rating>
  </ratings>
  <status>Ended</status>
  <set><name>Heat Collection</name><overview>All of them.</overview></set><collectionnumber>1</collectionnumber>
  <genre>Crime / Drama</genre><genre>Thriller</genre><tag>cops</tag><tag>heist</tag>
  <studio>Warner Bros.</studio><network>HBO</network>
  <director>Michael Mann</director><credits>Michael Mann</credits><writer>Someone Else</writer>
  <uniqueid type="imdb" default="true">tt0113277</uniqueid><uniqueid type="tmdb">949</uniqueid>
  <uniqueid type="TVMaze">77</uniqueid><uniqueid type="tvdb"></uniqueid>
  <actor><name>Robert De Niro</name><role>Neil McCauley</role><order>1</order><thumb>https://x/y.jpg</thumb></actor>
  <actor><name>Al Pacino</name><role>Vincent Hanna</role><order>0</order></actor>
  <fileinfo><streamdetails><video><durationinseconds>6600</durationinseconds></video></streamdetails></fileinfo>
  <epbookmark>12.5</epbookmark>
</movie>"#;

    #[test]
    fn rich_movie() {
        let m = parse(RICH);
        assert_eq!(m.title.as_deref(), Some("Heat"));
        assert_eq!(m.original_title.as_deref(), Some("Heat (1995)"));
        assert_eq!(m.sort_title.as_deref(), Some("Heat 01"));
        assert_eq!(m.tagline.as_deref(), Some("A Los Angeles crime saga"));
        assert_eq!(m.outline.as_deref(), Some("Short."));
        assert_eq!(
            m.plot.as_deref(),
            Some("First paragraph.\n\nSecond bold one & more.")
        );
        assert_eq!(
            (m.year, m.premiered.as_deref()),
            (Some(1995), Some("1995-12-15"))
        );
        assert_eq!(m.runtime_min, Some(110));
        assert_eq!(m.official_rating.as_deref(), Some("R"));
        assert_eq!(
            (m.rating, m.votes, m.critic_rating),
            (Some(8.3), Some(1_234_567), Some(87.0))
        );
        assert_eq!(m.ratings.len(), 2);
        assert_eq!(m.status.as_deref(), Some("Ended"));
        let c = m.collection.unwrap();
        assert_eq!(
            (c.name.as_str(), c.overview.as_deref(), c.number),
            ("Heat Collection", Some("All of them."), Some(1))
        );
        assert_eq!(m.genres, ["Crime", "Drama", "Thriller"]);
        assert_eq!(m.tags, ["cops", "heist"]);
        assert_eq!(
            (m.studios, m.networks),
            (vec!["Warner Bros.".to_string()], vec!["HBO".to_string()])
        );
        assert_eq!(m.directors, ["Michael Mann"]);
        assert_eq!(m.writers, ["Michael Mann", "Someone Else"]);
        assert_eq!(m.ids.imdb.as_deref(), Some("tt0113277"));
        assert_eq!(m.ids.tmdb.as_deref(), Some("949"));
        assert_eq!(m.ids.tvdb, None);
        assert_eq!(m.extra_ids.get("tvmaze").map(String::as_str), Some("77"));
        let names: Vec<_> = m.cast.iter().map(|c| (c.name.as_str(), c.order)).collect();
        assert_eq!(names, [("Al Pacino", 0), ("Robert De Niro", 1)]);
        assert_eq!(m.cast[1].role.as_deref(), Some("Neil McCauley"));
        assert_eq!(m.cast[1].thumb.as_deref(), Some("https://x/y.jpg"));
    }

    #[test]
    fn table() {
        type Case = (&'static str, fn(&Meta) -> bool);
        let cases: &[Case] = &[
            // BOM, CRLF
            ("\u{feff}<movie>\r\n<title>B</title>\r\n</movie>", |m| {
                m.title.as_deref() == Some("B")
            }),
            // year only / bad dates
            ("<movie><premiered>2001</premiered></movie>", |m| {
                m.premiered.as_deref() == Some("2001") && m.year == Some(2001)
            }),
            ("<movie><premiered>0000-00-00</premiered></movie>", |m| {
                m.premiered.is_none() && m.year.is_none()
            }),
            ("<movie><premiered>2001-13-40</premiered></movie>", |m| {
                m.premiered.as_deref() == Some("2001")
            }),
            (
                "<movie><year>0</year><aired>2010-02-03T10:00:00</aired></movie>",
                |m| m.aired.as_deref() == Some("2010-02-03") && m.year == Some(2010),
            ),
            // entities: unknown and DTD-defined ones stay literal, nothing expands
            (
                "<!DOCTYPE m [<!ENTITY a \"&b;&b;\"><!ENTITY b \"&c;&c;\">]><movie><title>&a;&#65;&#x42;</title></movie>",
                |m| m.title.as_deref() == Some("&a;AB"),
            ),
            ("<movie><title>&amp;lt;</title></movie>", |m| {
                m.title.as_deref() == Some("&lt;")
            }),
            // html in plot, a literal tag survives, paragraphs kept
            (
                "<movie><plot><![CDATA[<p>One</p><p>Two <i>x</i></p>a <weird> b]]></plot></movie>",
                |m| m.plot.as_deref() == Some("One\n\nTwo x\n\na <weird> b"),
            ),
            // legacy ids, bare url, ids on tvshow
            ("<movie><id>tt0000001</id></movie>", |m| {
                m.ids.imdb.as_deref() == Some("tt0000001")
            }),
            ("<tvshow><id>81189</id></tvshow>", |m| {
                m.ids.tvdb.as_deref() == Some("81189")
            }),
            ("<movie><id>123</id></movie>", |m| m.ids.is_empty()),
            (
                "https://www.imdb.com/title/tt7654321/\nhttps://www.themoviedb.org/movie/55-x",
                |m| {
                    m.ids.imdb.as_deref() == Some("tt7654321")
                        && m.ids.tmdb.as_deref() == Some("55")
                },
            ),
            // legacy rating + votes, rating on another scale
            (
                "<movie><rating>7.0</rating><votes>1,000</votes></movie>",
                |m| m.rating == Some(7.0) && m.votes == Some(1000),
            ),
            (
                "<movie><ratings><rating name='x' max='5'><value>4</value></rating></ratings></movie>",
                |m| m.rating == Some(8.0),
            ),
            ("<movie><criticrating>64</criticrating></movie>", |m| {
                m.critic_rating == Some(64.0)
            }),
            // episode
            (
                "<episodedetails><season>2</season><episode>5</episode><displayseason>0</displayseason><displayepisode>3</displayepisode><aired>2020-05-06</aired><epbookmark>1</epbookmark></episodedetails>",
                |m| {
                    (m.season, m.episode, m.display_season, m.display_episode)
                        == (Some(2), Some(5), Some(0), Some(3))
                        && m.aired.as_deref() == Some("2020-05-06")
                },
            ),
            // series level
            (
                "<tvshow><title>S</title><status>Continuing</status><studio>HBO</studio><enddate>2030-01-01</enddate><season>-1</season><actor><name>A</name></actor></tvshow>",
                |m| {
                    m.status.as_deref() == Some("Continuing")
                        && m.studios == ["HBO"]
                        && m.end_date.as_deref() == Some("2030-01-01")
                        && m.season.is_none()
                        && m.cast.len() == 1
                },
            ),
            // season.nfo
            (
                "<season><seasonnumber>3</seasonnumber><title>Three</title><plot>P</plot></season>",
                |m| m.season == Some(3) && m.title.as_deref() == Some("Three"),
            ),
            // legacy <set> text, set name not mistaken for title
            ("<movie><set>Old Set</set><title>T</title></movie>", |m| {
                m.collection.as_ref().is_some_and(|c| c.name == "Old Set")
                    && m.title.as_deref() == Some("T")
            }),
            ("<movie><set><name>S</name></set></movie>", |m| {
                m.title.is_none()
            }),
            // actor thumbs / names do not leak into top level
            (
                "<movie><actor><name>A</name><thumb>t</thumb></actor><title>T</title></movie>",
                |m| m.title.as_deref() == Some("T") && m.cast[0].thumb.as_deref() == Some("t"),
            ),
            // actor without order keeps file order; without a name is dropped
            (
                "<movie><actor><name>B</name></actor><actor><role>x</role></actor><actor><name>A</name></actor></movie>",
                |m| m.cast.iter().map(|c| c.name.as_str()).collect::<Vec<_>>() == ["B", "A"],
            ),
            // runtime variants
            ("<movie><runtime>0</runtime></movie>", |m| {
                m.runtime_min.is_none()
            }),
            ("<movie><runtime>92 min</runtime></movie>", |m| {
                m.runtime_min == Some(92)
            }),
            // malformed: truncated, unbalanced, empty, binary-ish, no panic on odd bytes
            ("<movie><title>T</title><actor><name>A", |m| {
                m.title.as_deref() == Some("T") && m.cast.is_empty()
            }),
            ("<<<>>></movie><title", |m| m.title.is_none()),
            ("", |m| *m == Meta::default()),
            ("<movie><title>é日本\u{0}</title></movie>", |m| {
                m.title.is_some()
            }),
        ];
        for (xml, ok) in cases {
            assert!(ok(&parse(xml)), "{xml}");
        }
    }

    #[test]
    fn huge_input_is_linear_enough() {
        let mut x = String::from("<movie>");
        for i in 0..20_000 {
            x.push_str(&format!("<actor><name>N{i}</name></actor>"));
        }
        x.push_str("<title>T</title></movie>");
        let m = parse(&x);
        assert_eq!((m.title.as_deref(), m.cast.len()), (Some("T"), MAX_CAST));
    }

    #[test]
    fn garbage_is_empty() {
        let m = parse("not xml <title>unclosed");
        assert_eq!(m.title, None);
    }
}
