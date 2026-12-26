//! 돌려 찍은 면 사진을 검사에 쓰는 부분.
//! 설정과 면의 자리 수를 보고 쓸지 정한다. 읽은 자료는 파일이 바뀔 때까지 보관한다.
//! 그 자료로 면 맞춤의 답을 낸다.

use screw_rs::face_match::turned::{self, FacePhotos, Outcome, Turned, TurnedPic};
use screw_rs::face_match::{self, CamEvidence, FaceAnswer, FaceLayout, FacePic, Matcher};
use screw_rs::face::FaceDef;
use screw_rs::inspect::Reference;
use screw_rs::model::Det;
use screw_rs::settings::Settings;
use screw_rs::store::Dict;
use screw_rs::store::turned::{TurnedEntry, usable_paths};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub fn wanted(matcher: Matcher, photos: FacePhotos) -> bool {
    matcher == Matcher::New && photos == FacePhotos::Turned
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlanItem {
    pub face: u32,
    pub entry: TurnedEntry,
    pub path: PathBuf,
    pub stamp: Option<(u64, i128)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub code: String,
    pub items: Vec<PlanItem>,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

pub fn plan_with(data: &Dict, dir: &Path, code: &str, n: i64, stamp: impl Fn(&Path) -> Option<(u64, i128)>) -> Plan {
    let items = usable_paths(data, dir, code, n).into_iter().map(|(face, entry, path)| PlanItem { face, stamp: stamp(&path), entry, path }).collect();
    Plan { code: code.to_string(), items }
}

pub fn plan_of(data: &Dict, dir: &Path, code: &str, n: i64) -> Plan {
    plan_with(data, dir, code, n, |p| {
        let m = std::fs::symlink_metadata(p).ok().filter(|m| m.is_file())?;
        Some((m.len(), screw_rs::store::mtime_ns(p).unwrap_or(0)))
    })
}

pub fn plan_for(s: &Settings, defs: &[Option<FaceDef>], by_face: &[Option<Reference>], data: &Dict, dir: &Path, code: &str, n: i64) -> Option<Plan> {
    if !s.auto_face || !wanted(s.face_matcher(), s.face_photos()) {
        return None;
    }
    if super::matched::matcher_for(s.face_matcher(), defs, by_face) != Matcher::New {
        return None;
    }
    usable_plan(plan_of(data, dir, code, n), &super::matched::layouts(by_face))
}

pub fn usable_plan(plan: Plan, layouts: &[FaceLayout]) -> Option<Plan> {
    let pair: Vec<u32> = layouts.iter().filter(|l| l.spots.len() == 2).map(|l| l.face).collect();
    let items: Vec<PlanItem> = plan.items.into_iter().filter(|i| i.stamp.is_some() && pair.contains(&i.face)).collect();
    let mut have: Vec<(u32, Vec<u32>)> = vec![];
    for i in &items {
        match have.iter_mut().find(|(f, _)| *f == i.face) {
            Some((_, v)) => v.push(i.entry.turn),
            None => have.push((i.face, vec![i.entry.turn])),
        }
    }
    turned::ready_faces(&have, layouts).then(|| Plan { code: plan.code, items })
}

#[derive(Debug, Default)]
pub struct Cache {
    plan: Option<Plan>,
    built: Option<Arc<Turned>>,
    pub builds: usize,
}

impl Cache {
    pub fn get<L: FnMut(&Path) -> Option<FacePic>>(&mut self, plan: &Plan, mut load: L) -> (Arc<Turned>, Vec<PathBuf>) {
        if let (Some(p), Some(b)) = (&self.plan, &self.built)
            && p == plan
        {
            return (Arc::clone(b), vec![]);
        }
        let mut bad = vec![];
        let mut list = vec![];
        for it in &plan.items {
            match it.stamp.and_then(|_| load(&it.path)) {
                Some(pic) => list.push((it.face, TurnedPic { turn: it.entry.turn, place: it.entry.place, pic: Arc::new(pic) })),
                None => bad.push(it.path.clone()),
            }
        }
        let t = Arc::new(Turned::new(list));
        self.plan = Some(plan.clone());
        self.built = Some(Arc::clone(&t));
        self.builds += 1;
        (t, bad)
    }

    pub fn clear(&mut self) {
        self.plan = None;
        self.built = None;
    }

    pub fn holds(&self) -> bool {
        self.built.is_some()
    }
}

pub fn answer_of<T: std::ops::Deref<Target = Turned>>(
    worker: Option<(bool, Option<&CamEvidence>)>,
    all: &[Det],
    frame: (usize, usize),
    layouts: &[FaceLayout],
    chosen: Option<u32>,
    get: impl FnOnce() -> Option<T>,
) -> (Vec<Det>, Option<FaceAnswer>, Option<Outcome>) {
    let match_dets: Vec<Det> = all.iter().copied().filter(|d| d.conf >= face_match::guard::CONF_SNAP).collect();
    match worker {
        Some((true, Some(ev))) => {
            let o = turned::decide_with(&match_dets, frame, layouts, ev, chosen, get);
            (match_dets, Some(o.answer.clone()), Some(o))
        }
        _ => (match_dets, None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use screw_rs::store::Py;
    use screw_rs::store::pyjson::loads;
    use screw_rs::store::turned::with_turned;

    const FILE: &str = r#"{"PART-01": {"3": {"created": "B3", "size": [1024, 768], "points": [[0.15, 0.7, 0.03], [0.6, 0.72, 0.03]], "count": 2, "photo": "PART-01_f3.jpg"},
                                     "5": {"created": "B5", "size": [1024, 768], "points": [[0.3, 0.4, 0.03], [0.7, 0.4, 0.03]], "count": 2, "photo": "PART-01_f5.jpg"}}}"#;

    fn entry(face: u32, turn: u32, base: &str) -> TurnedEntry {
        TurnedEntry { turn, place: [[-1.0, 0.0, 1000.0], [0.0, -1.0, 700.0]], photo: format!("PART-01_f{face}_t{turn:03}.jpg"), created: "C".into(), base_created: base.into() }
    }

    fn data(bases: (&str, &str)) -> Dict {
        let mut d = loads(FILE).unwrap().as_dict().unwrap().clone();
        for (f, b) in [(3u32, bases.0), (5, bases.1)] {
            let list: Vec<TurnedEntry> = [90, 180, 270].iter().map(|&t| entry(f, t, b)).collect();
            d = with_turned(&d, "PART-01", &Py::from(i64::from(f)), &list).unwrap();
        }
        d
    }

    #[test]
    fn turned_photos_are_wanted_only_by_the_new_matcher_with_face_photos_not_one() {
        assert!(wanted(Matcher::New, FacePhotos::Turned));
        assert!(!wanted(Matcher::New, FacePhotos::One), "face_photos one = 등록 사진 한 장만으로 맞추기");
        assert!(!wanted(Matcher::Old, FacePhotos::Turned), "face_matcher old 는 돌려 찍은 사진을 쓰지 않는다");
        assert!(!wanted(Matcher::Old, FacePhotos::One));
    }

    #[test]
    fn plan_lists_fresh_photos_with_their_files() {
        let d = data(("B3", "B5"));
        let p = plan_with(&d, Path::new("/faces"), "PART-01", 5, |_| Some((10, 20)));
        assert_eq!(p.items.len(), 6);
        assert_eq!(p.items[0].path, Path::new("/faces/PART-01_f3_t090.jpg"));
        assert_eq!(p.items[5].path, Path::new("/faces/PART-01_f5_t270.jpg"));
        let p = plan_with(&data(("B3", "old")), Path::new("/faces"), "PART-01", 5, |_| Some((10, 20)));
        assert_eq!(p.items.iter().map(|i| i.face).collect::<Vec<_>>(), vec![3, 3, 3]);
        let none = plan_with(&loads(FILE).unwrap().as_dict().unwrap().clone(), Path::new("/faces"), "PART-01", 5, |_| Some((1, 1)));
        assert!(none.is_empty());
    }

    fn two_pair_layouts() -> Vec<FaceLayout> {
        vec![
            FaceLayout { face: 1, spots: vec![[100.0, 100.0, 20.0], [300.0, 100.0, 20.0], [100.0, 300.0, 20.0]] },
            FaceLayout { face: 3, spots: vec![[154.0, 538.0, 31.0], [614.0, 553.0, 31.0]] },
            FaceLayout { face: 5, spots: vec![[307.0, 307.0, 31.0], [717.0, 307.0, 31.0]] },
        ]
    }

    #[test]
    fn a_plan_that_cannot_run_pass_two_reads_no_photo() {
        let ls = two_pair_layouts();
        let full = plan_with(&data(("B3", "B5")), Path::new("/faces"), "PART-01", 5, |_| Some((10, 20)));
        assert_eq!(usable_plan(full.clone(), &ls).map(|p| p.items.len()), Some(6));
        let re5 = plan_with(&data(("B3", "new")), Path::new("/faces"), "PART-01", 5, |_| Some((10, 20)));
        assert_eq!(re5.items.len(), 3);
        assert_eq!(usable_plan(re5, &ls), None);
        let mut miss = full.clone();
        miss.items[4].stamp = None;
        assert_eq!(usable_plan(miss, &ls), None);
        let mut extra = full.clone();
        let mut it = extra.items[0].clone();
        it.face = 1;
        extra.items.push(it);
        assert_eq!(usable_plan(extra, &ls).map(|p| p.items.iter().all(|i| i.face != 1)), Some(true));
        assert_eq!(usable_plan(full, &ls[..2]), None);
    }

    #[test]
    fn cache_builds_once_per_plan_and_skips_missing_files() {
        let d = data(("B3", "B5"));
        let mut p = plan_with(&d, Path::new("/faces"), "PART-01", 5, |_| Some((10, 20)));
        let mut c = Cache::default();
        let mut loads = 0;
        let (t, bad) = c.get(&p, |_| {
            loads += 1;
            Some(FacePic::default())
        });
        assert_eq!((loads, bad.len(), t.photos(3).len(), t.photos(5).len(), c.builds), (6, 0, 3, 3, 1));
        let (_, _) = c.get(&p, |_| panic!("같은 계획이면 다시 읽지 않는다"));
        assert_eq!(c.builds, 1);
        p.items[5].stamp = None;
        let (t, bad) = c.get(&p, |_| Some(FacePic::default()));
        assert_eq!((c.builds, t.photos(5).len(), bad.len()), (2, 2, 1));
        assert!(!t.ready(&[FaceLayout { face: 5, spots: vec![[0.0, 0.0, 1.0], [0.0, 9.0, 1.0]] }]), "5면 270 이 없으면 두 번째 판단은 돌지 않는다");
        c.clear();
        assert!(!c.holds());
    }

    #[test]
    fn without_worker_evidence_there_is_no_answer() {
        let dets = vec![Det { x: 1.0, y: 2.0, r: 3.0, conf: 0.02 }, Det { x: 5.0, y: 6.0, r: 3.0, conf: 0.5 }];
        let never = || -> Option<Arc<Turned>> { panic!("사진 증거가 없으면 돌려 찍은 사진을 묻지 않는다") };
        let (d, a, o) = answer_of(None, &dets, (1024, 768), &[], None, never);
        assert_eq!((d.len(), a, o), (1, None, None));
        let (_, a, o) = answer_of(Some((true, None)), &dets, (1024, 768), &[], None, never);
        assert_eq!((a, o), (None, None));
        let (_, a, _) = answer_of(Some((false, Some(&CamEvidence::default()))), &dets, (1024, 768), &[], None, never);
        assert_eq!(a, None);
    }
}
