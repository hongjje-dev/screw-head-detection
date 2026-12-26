//! 하루치 기록 파일을 다루는 순수 부분.
//! 줄 나누기, 늘어난 부분만 이어 읽기(DayCache), 지울 줄과 사진 고르기, 지운 결과 셈.

use super::Error;
use super::calc::{date_ok, id_ok, line_id, parse_lines, photo_id};
use super::pyjson::{Dict, Py};
use std::collections::HashSet;
use std::sync::Arc;

pub fn py_ws(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

pub fn py_strip_bytes(b: &[u8]) -> &[u8] {
    let s = b.iter().position(|c| !py_ws(*c)).unwrap_or(b.len());
    let e = b.iter().rposition(|c| !py_ws(*c)).map_or(s, |i| i + 1);
    &b[s..e]
}

pub fn has_text(b: &[u8]) -> bool {
    b.iter().any(|c| !py_ws(*c))
}

pub fn split_lines(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut i = 0;
    std::iter::from_fn(move || {
        if i >= data.len() {
            return None;
        }
        let start = i;
        while i < data.len() && data[i] != b'\n' && data[i] != b'\r' {
            i += 1;
        }
        let line = &data[start..i];
        if i < data.len() {
            i += if data[i] == b'\r' && data.get(i + 1) == Some(&b'\n') { 2 } else { 1 };
        }
        Some(line)
    })
}

pub fn keep_newlines(data: &[u8]) -> Vec<&[u8]> {
    data.split_inclusive(|c| *c == b'\n').collect()
}

pub fn count_lines(data: &[u8]) -> usize {
    split_lines(data)
        .filter(|l| {
            let t = py_strip_bytes(l);
            t.starts_with(b"{") && t.ends_with(b"}")
        })
        .count()
}

pub type Recs = Arc<Vec<Arc<Dict>>>;

#[derive(Clone, Debug, PartialEq)]
pub struct DayCache {
    pub sig: (u64, i128, u64),
    pub pos: u64,
    pub end: Vec<u8>,
    pub recs: Recs,
    pub out: Recs,
}

pub fn read_from(hit: Option<&DayCache>, ino: u64, size: u64) -> (u64, Vec<u8>, Recs) {
    match hit {
        Some(h) if h.sig.0 == ino && size >= h.pos => (h.pos, h.end.clone(), h.recs.clone()),
        _ => (0, vec![], Arc::new(vec![])),
    }
}

pub fn merge_day(sig: (u64, i128, u64), pos: u64, end: &[u8], recs: &[Arc<Dict>], data: &[u8]) -> DayCache {
    let cut = data.iter().rposition(|c| *c == b'\n').map_or(0, |i| i + 1);
    let all: Recs = Arc::new(recs.iter().cloned().chain(parse_lines(&data[..cut]).into_iter().map(Arc::new)).collect());
    let tail = &data[cut..];
    let out = if has_text(tail) { Arc::new(all.iter().cloned().chain(parse_lines(tail).into_iter().map(Arc::new)).collect()) } else { all.clone() };
    let joined: Vec<u8> = end.iter().chain(&data[..cut]).copied().collect();
    let end = joined[joined.len().saturating_sub(32)..].to_vec();
    DayCache { sig, pos: pos + cut as u64, end, recs: all, out }
}

pub fn delete_args(day: &Py, ids: &Py) -> Result<(String, HashSet<String>), Error> {
    let day = day.as_str().filter(|d| date_ok(d)).ok_or_else(|| Error::Value("날짜가 잘못됐습니다 (예: 2024-09-20)".into()))?;
    match ids.as_list() {
        Some(l) if l.iter().all(|i| i.as_str().is_some_and(id_ok)) => Ok((day.to_string(), l.iter().filter_map(|i| i.as_str().map(str::to_string)).collect())),
        _ => Err(Error::Value("기록 번호가 잘못됐습니다".into())),
    }
}

pub fn line_hits(lines: &[&[u8]], want: &HashSet<String>) -> (HashSet<String>, Vec<(usize, String)>) {
    let parsed: Vec<(usize, String)> = lines.iter().enumerate().filter_map(|(k, l)| line_id(l).map(|r| (k, r))).collect();
    let known = parsed.iter().map(|(_, r)| r.clone()).collect();
    let hit = parsed.into_iter().filter(|(_, r)| want.contains(r)).collect();
    (known, hit)
}

pub fn photo_owner(name: &str, known: &HashSet<String>, found: &HashSet<String>) -> Option<String> {
    let stem = name.strip_suffix(".jpg")?;
    let rid = if known.contains(stem) { stem.to_string() } else { photo_id(name) };
    (found.contains(&rid) && !name.starts_with("compare_")).then_some(rid)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fate {
    Kept,
    Removed(u64),
    Missing,
    Stuck { rid: String, why: &'static str },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhotoTally {
    pub files: usize,
    pub freed: u64,
    pub gone: HashSet<String>,
    pub left: HashSet<String>,
    pub stuck: HashSet<String>,
    pub error: String,
}

impl PhotoTally {
    pub fn images_gone(&self) -> usize {
        self.gone.difference(&self.left).count()
    }
}

pub fn tally<'a>(fates: impl IntoIterator<Item = (&'a str, &'a Fate)>) -> PhotoTally {
    fates.into_iter().fold(PhotoTally::default(), |mut t, (name, fate)| {
        match fate {
            Fate::Kept => {
                t.left.insert(photo_id(name));
            }
            Fate::Removed(size) => {
                t.files += 1;
                t.freed += size;
                t.gone.insert(photo_id(name));
            }
            Fate::Missing => {}
            Fate::Stuck { rid, why } => {
                t.stuck.insert(rid.clone());
                t.left.insert(photo_id(name));
                t.error = format!("사진을 지우지 못한 기록이 있습니다 ({why}). 그 기록은 남겼습니다");
            }
        }
        t
    })
}

pub fn drop_plan<'a>(lines: &[&'a [u8]], hit: &[(usize, String)], stuck: &HashSet<String>) -> (usize, Vec<&'a [u8]>, Vec<String>) {
    let drop: HashSet<usize> = hit.iter().filter(|(_, r)| !stuck.contains(r)).map(|(k, _)| *k).collect();
    let rest = lines.iter().enumerate().filter(|(k, _)| !drop.contains(k)).map(|(_, l)| *l).collect();
    let ids: std::collections::BTreeSet<&String> = hit.iter().filter(|(k, _)| drop.contains(k)).map(|(_, r)| r).collect();
    (drop.len(), rest, ids.into_iter().cloned().collect())
}

pub fn marks_without(marks: &Py, want: &HashSet<String>, stuck: &HashSet<String>) -> Option<Dict> {
    let m = marks.as_dict()?;
    let drop = |k: &str| want.contains(k) && !stuck.contains(k);
    m.keys().any(drop).then(|| Dict(m.0.iter().filter(|(k, _)| !drop(k)).cloned().collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pydict;

    fn set(v: &[&str]) -> HashSet<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn line_splitting_like_python() {
        assert_eq!(split_lines(b"a\nb\r\nc\rd").collect::<Vec<_>>(), [&b"a"[..], b"b", b"c", b"d"]);
        assert_eq!(split_lines(b"a\n\n").collect::<Vec<_>>(), [&b"a"[..], b""]);
        assert_eq!(split_lines(b"").count(), 0);
        assert_eq!(keep_newlines(b"a\nb\n"), [&b"a\n"[..], b"b\n"]);
        assert_eq!(keep_newlines(b"a\nb"), [&b"a\n"[..], b"b"]);
        assert_eq!(keep_newlines(b"a\n\nb"), [&b"a\n"[..], b"\n", b"b"]);
        assert!(keep_newlines(b"").is_empty());
        assert_eq!(py_strip_bytes(b"\x0b {} \x0c\n"), b"{}");
        assert_eq!(py_strip_bytes(b" \t"), b"");
        assert!(!has_text(b" \r\n\x0b\x0c") && has_text(b"\n x"));
    }

    #[test]
    fn count_lines_counts_brace_lines_only() {
        assert_eq!(count_lines(b"{\"a\": 1}\n \t{}\r\n{bad\n[1]\n\n{\"x\"}\r{}"), 4);
        assert_eq!(count_lines(b""), 0);
        assert_eq!(count_lines(b"{"), 0);
    }

    fn line(id: &str) -> String {
        format!("{{\"id\": \"{id}\", \"screws\": []}}\n")
    }

    #[test]
    fn merge_day_keeps_only_finished_lines() {
        let sig = (1, 2, 3);
        let data = format!("{}{}{{\"id\": \"c\"", line("a"), line("b"));
        let c = merge_day(sig, 0, b"", &[], data.as_bytes());
        assert_eq!(c.recs.iter().map(|r| r.at("id").as_str().unwrap()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(c.out, c.recs);
        assert_eq!(c.pos, (line("a").len() + line("b").len()) as u64);
        assert_eq!(c.end, data.as_bytes()[c.pos as usize - 32..c.pos as usize]);
        let c2 = merge_day(sig, c.pos, &c.end, &c.recs, b"{\"id\": \"c\", \"screws\": []}");
        assert_eq!((c2.recs.len(), c2.out.len(), c2.pos), (2, 3, c.pos));
        assert!(Arc::ptr_eq(&c.recs[0], &c2.out[0]));
        let c3 = merge_day(sig, 0, b"", &[], format!("{} \n  ", line("a")).as_bytes());
        assert!(Arc::ptr_eq(&c3.recs, &c3.out));
        let c4 = merge_day(sig, 7, b"xyz", &[], b"");
        assert_eq!((c4.pos, c4.end.as_slice(), c4.recs.len()), (7, &b"xyz"[..], 0));
    }

    #[test]
    fn read_from_continues_only_the_same_growing_file() {
        let c = merge_day((5, 0, 40), 0, b"", &[], line("a").as_bytes());
        assert_eq!(read_from(Some(&c), 5, c.pos).0, c.pos);
        assert_eq!(read_from(Some(&c), 5, c.pos + 10).0, c.pos);
        assert_eq!(read_from(Some(&c), 5, c.pos - 1).0, 0);
        assert_eq!(read_from(Some(&c), 6, c.pos + 10).0, 0);
        assert_eq!(read_from(None, 5, 100), (0, vec![], Arc::new(vec![])));
    }

    #[test]
    fn delete_args_check_shape() {
        let ok = delete_args(&Py::from("2024-09-20"), &Py::List(vec![Py::from("a1"), Py::from("a1")])).unwrap();
        assert_eq!(ok, ("2024-09-20".to_string(), set(&["a1"])));
        let msg = |r: Result<_, Error>| match r {
            Err(Error::Value(m)) => m,
            _ => "?".into(),
        };
        for d in [Py::from("2024-9-20"), Py::Null, Py::Int(20240920), Py::from("../x")] {
            assert_eq!(msg(delete_args(&d, &Py::List(vec![]))), "날짜가 잘못됐습니다 (예: 2024-09-20)");
        }
        for ids in [Py::from("a1"), Py::List(vec![Py::Int(1)]), Py::List(vec![Py::from("../a")]), Py::Null] {
            assert_eq!(msg(delete_args(&Py::from("2024-09-20"), &ids)), "기록 번호가 잘못됐습니다");
        }
        assert_eq!(delete_args(&Py::from("2024-09-20"), &Py::List(vec![])).unwrap().1.len(), 0);
    }

    #[test]
    fn line_hits_finds_ids_and_skips_odd_lines() {
        let text = format!("{}{{bad\n{}\n{{\"image\": \"old.jpg\"}}\n{}", line("a"), line("b"), line("a"));
        let lines = keep_newlines(text.as_bytes());
        let (known, hit) = line_hits(&lines, &set(&["a", "old", "zz"]));
        assert_eq!(known, set(&["a", "b", "old"]));
        assert_eq!(hit, [(0, "a".to_string()), (4, "old".to_string()), (5, "a".to_string())]);
        assert_eq!(line_hits(&[], &set(&["a"])), (HashSet::new(), vec![]));
    }

    #[test]
    fn photo_owner_rules() {
        let known = set(&["a", "b_t", "030405_100"]);
        let found = set(&["a", "b_t", "030405_100"]);
        let own = |n: &str| photo_owner(n, &known, &found);
        assert_eq!(own("a.jpg").as_deref(), Some("a"));
        assert_eq!(own("a_t.jpg").as_deref(), Some("a"));
        assert_eq!(own("030405_100_result.jpg").as_deref(), Some("030405_100"));
        assert_eq!(own("b_t.jpg").as_deref(), Some("b_t"));
        assert_eq!(own("c.jpg"), None);
        assert_eq!(own("compare_a.jpg"), None);
        assert_eq!(own("a.png"), None);
        assert_eq!(photo_owner("a.jpg", &known, &set(&["b_t"])), None);
        assert_eq!(photo_owner(".jpg", &set(&[""]), &set(&[""])).as_deref(), Some(""));
    }

    #[test]
    fn tally_counts_removed_kept_and_stuck() {
        let stuck = |rid: &str| Fate::Stuck { rid: rid.into(), why: "파일을 지우거나 고칠 권한이 없습니다" };
        let fates = [
            ("a.jpg".to_string(), Fate::Removed(100)),
            ("a_t.jpg".to_string(), Fate::Removed(5)),
            ("b.jpg".to_string(), Fate::Removed(30)),
            ("b_result.jpg".to_string(), stuck("b")),
            ("c.jpg".to_string(), Fate::Kept),
            ("d.jpg".to_string(), Fate::Missing),
            ("e.jpg".to_string(), Fate::Stuck { rid: "e".into(), why: "디스크가 읽기 전용입니다" }),
        ];
        let t = tally(fates.iter().map(|(n, f)| (n.as_str(), f)));
        assert_eq!((t.files, t.freed), (3, 135));
        assert_eq!(t.gone, set(&["a", "b"]));
        assert_eq!(t.left, set(&["b", "c", "e"]));
        assert_eq!(t.stuck, set(&["b", "e"]));
        assert_eq!(t.images_gone(), 1);
        assert_eq!(t.error, "사진을 지우지 못한 기록이 있습니다 (디스크가 읽기 전용입니다). 그 기록은 남겼습니다");
        assert_eq!(tally([]), PhotoTally::default());
    }

    #[test]
    fn drop_plan_keeps_stuck_lines_and_bytes() {
        let text = format!("{}junk\r\n{}{}{}", line("a"), line("b"), line("a"), line("c").trim_end());
        let lines = keep_newlines(text.as_bytes());
        let (_, hit) = line_hits(&lines, &set(&["a", "b", "c"]));
        let (n, rest, ids) = drop_plan(&lines, &hit, &set(&["b"]));
        assert_eq!((n, ids), (3, vec!["a".to_string(), "c".to_string()]));
        assert_eq!(rest.concat(), format!("junk\r\n{}", line("b")).into_bytes());
        let (n, rest, ids) = drop_plan(&lines, &hit, &set(&["a", "b", "c"]));
        assert_eq!((n, rest.concat(), ids.len()), (0, text.clone().into_bytes(), 0));
        let (n, rest, _) = drop_plan(&lines, &[], &HashSet::new());
        assert_eq!((n, rest.len()), (0, lines.len()));
    }

    #[test]
    fn marks_without_drops_only_deleted_ids() {
        let m = Py::Dict(pydict![("a", Py::Dict(pydict![("mark", "error")])), ("b", 1i64), ("c", Py::Null)]);
        let got = marks_without(&m, &set(&["a", "c", "zz"]), &set(&["c"])).unwrap();
        assert_eq!(got.keys().collect::<Vec<_>>(), ["b", "c"]);
        assert_eq!(marks_without(&m, &set(&["zz"]), &HashSet::new()), None);
        assert_eq!(marks_without(&m, &set(&["a"]), &set(&["a"])), None);
        assert_eq!(marks_without(&Py::List(vec![]), &set(&["a"]), &HashSet::new()), None);
        assert_eq!(marks_without(&m, &set(&["a", "b", "c"]), &HashSet::new()), Some(Dict::new()));
    }
}
