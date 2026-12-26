//! 기록 저장 폴더를 바꾸는 요청을 처리한다.
//! 폴더가 사라졌다가 다시 나타나면 저장소를 새로 연다.

use super::{Inspector, day_of, lock, os_text};
use crate::inspector::logic::{self, err, ok_with};
use screw_rs::settings::Val;
use screw_rs::store::rootwatch::{RootWatch, Seen};
use screw_rs::store::{Dict, Py, Store, place};

impl Inspector {
    pub(super) fn records_dir_act(&self, data: &Dict) -> (Py, u16) {
        let Py::Str(typed) = data.at("dir") else { return (err(place::REFUSE_TEXT), 400) };
        let Some(_busy) = self.hold_busy() else { return (err(logic::BUSY_TEXT), 409) };
        if let Some(e) = place::switch_refusal(self.cmp.busy()) {
            return (err(e), 409);
        }
        let home = std::env::var("HOME").unwrap_or_default();
        let dir = match place::accept(typed, &home, &place::probe_name(std::process::id()), &place::RealFs) {
            Ok(a) => a.dir,
            Err(e) => return (err(e), 400),
        };
        let text = dir.to_string_lossy().into_owned();
        if lock(&self.core).store.root == dir {
            return (ok_with(vec![("dir", text.into())]), 200);
        }
        let fresh = Store::new(&dir);
        let day = day_of(self.clock.now());
        {
            let mut c = lock(&self.core);
            let was = c.settings.data.records_dir.clone();
            let old = std::mem::replace(&mut c.store, fresh);
            c.settings.data = c.settings.data.with(&[("records_dir".to_string(), Val::Str(text.clone()))]);
            if let Err(e) = c.settings.save() {
                c.store = old;
                c.settings.data = c.settings.data.with(&[("records_dir".to_string(), Val::Str(was))]);
                return (err(format!("설정 파일을 쓰지 못했습니다: {}", os_text(&e))), 500);
            }
            c.auto_last = Py::Null;
            c.drop_hold();
            self.restore_core(&mut c, &day);
            *lock(&self.root_watch) = RootWatch::new(&dir, true);
        }
        self.fill_crops(&day);
        if let Some(m) = &self.mon {
            m.set_disk(&dir);
        }
        (ok_with(vec![("dir", text.into())]), 200)
    }

    pub(super) fn watch_root(&self, now: f64) {
        let w = lock(&self.root_watch).clone();
        if !w.due(now) {
            return;
        }
        let root = lock(&self.core).store.root.clone();
        let present = root.is_dir();
        let (next, seen) = w.seen(&root, present, now);
        if seen != Seen::Appeared {
            *lock(&self.root_watch) = next;
            return;
        }
        let Some(_busy) = self.hold_busy() else {
            *lock(&self.root_watch) = w.retry(now);
            return;
        };
        let fresh = Store::new(&root);
        let day = day_of(self.clock.now());
        {
            let mut c = lock(&self.core);
            if c.store.root != root {
                return;
            }
            c.store = fresh;
            c.auto_last = Py::Null;
            self.restore_core(&mut c, &day);
            *lock(&self.root_watch) = next;
        }
        self.fill_crops(&day);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{HandFrames, Options, Photo, SystemClock, lock};
    use super::*;
    use screw_rs::cv::Image;
    use screw_rs::gui::Action;
    use screw_rs::settings::SettingsFile;
    use screw_rs::store::{self, DateTime, loads};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    fn base(name: &str) -> PathBuf {
        let b = std::env::temp_dir().join(format!("screw_recdir_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&b);
        std::fs::create_dir_all(&b).unwrap();
        b
    }

    fn s(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    fn settings(b: &Path, a: &Path) -> (SettingsFile, String) {
        let file = b.join("settings.json");
        std::fs::write(&file, format!("{{\"records_dir\": \"{}\", \"zz_extra_note\": \"그대로\", \"auto_face\": false}}", s(a))).unwrap();
        let sf = SettingsFile::open(&file, b).unwrap();
        sf.save().unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        (sf, text)
    }

    fn inspector(sf: SettingsFile) -> Inspector {
        Inspector::new(sf, Box::new(HandFrames::new(true)), Arc::new(SystemClock), Options { no_monitor: true, ..Options::default() })
    }

    fn act(ins: &Inspector, path: &str, body: &str) -> (Py, u16) {
        ins.act_status(&Action::new(path, loads(body).unwrap()))
    }

    fn to_dir(ins: &Inspector, dir: &Path) -> (Py, u16) {
        act(ins, "/api/records/dir", &format!("{{\"dir\": \"{}\"}}", s(dir)))
    }

    fn record_one(ins: &Inspector) -> (bool, Dict) {
        let img = Image { w: 4, h: 4, bgr: vec![120; 48] };
        let mut c = lock(&ins.core);
        let (code, n, face) = ins.now_face(&mut c);
        let t = DateTime::now_local();
        let screw = loads(r#"{"n": 1, "x": 2, "y": 2, "r": 1, "status": "ok", "conf": 0.9}"#).unwrap();
        let mut res = Dict(vec![
            ("time".into(), format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second).into()),
            ("product".into(), code.into()),
            ("face".into(), face.into()),
            ("faces".into(), n.into()),
            ("found".into(), 1i64.into()),
            ("read".into(), 1i64.into()),
            ("screws".into(), Py::List(vec![screw])),
            ("size".into(), Py::List(vec![4i64.into(), 4i64.into()])),
        ]);
        let ok = ins.record(&mut c, &mut res, &Photo { img: &img, pre: None }).unwrap();
        (ok, res)
    }

    fn today_count(ins: &Inspector) -> i64 {
        ins.state_now().at("today").at("count").as_int().unwrap_or(-1) as i64
    }

    fn images(ins: &Inspector) -> i64 {
        ins.state_now().at("storage").at("images").as_int().unwrap_or(-1) as i64
    }

    fn snapshot(root: &Path) -> Vec<(String, u64, i64)> {
        use std::os::unix::fs::MetadataExt;
        let mut out = vec![];
        let mut todo = vec![root.to_path_buf()];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let m = e.metadata().unwrap();
                if m.is_dir() {
                    todo.push(e.path());
                } else {
                    out.push((s(e.path().strip_prefix(root).unwrap()), m.len(), m.mtime_nsec() + m.mtime() * 1_000_000_000));
                }
            }
        }
        out.sort();
        out
    }

    #[test]
    fn switching_moves_new_records_and_leaves_old_ones_alone() {
        let b = base("switch");
        let (a, bdir) = (b.join("A"), b.join("B"));
        std::fs::create_dir(&a).unwrap();
        let (sf, text_a) = settings(&b, &a);
        let ins = inspector(sf);
        assert!(record_one(&ins).0 && record_one(&ins).0);
        assert_eq!((today_count(&ins), images(&ins)), (2, 2));
        let in_a = snapshot(&a);
        assert_eq!(in_a.iter().filter(|f| f.0.ends_with(".jpg")).count(), 2, "{in_a:?}");
        let day = in_a[0].0.split('/').next().unwrap().to_string();
        let a_photo = in_a.iter().find(|f| f.0.ends_with(".jpg")).unwrap().0.clone();
        assert!(ins.image_bytes(&format!("/records/{a_photo}")).is_some(), "A 의 사진을 준다");
        let (reply, code) = to_dir(&ins, &bdir);
        assert_eq!((code, reply.at("dir")), (200, &Py::from(s(&bdir))), "{}", store::dumps(&reply));
        assert!(bdir.is_dir());
        assert_eq!(std::fs::read_dir(&bdir).unwrap().count(), 0, "시험 파일은 남지 않는다");
        let text_b = std::fs::read_to_string(b.join("settings.json")).unwrap();
        assert_eq!(text_b, text_a.replace(&s(&a), &s(&bdir)));
        assert!(text_b.contains("\"zz_extra_note\": \"그대로\""));
        assert_eq!(SettingsFile::open(&b.join("settings.json"), &b).unwrap().data.records_dir, s(&bdir));
        assert_eq!((today_count(&ins), images(&ins)), (0, 0));
        assert_eq!(ins.state_now().at("settings").at("records_dir"), &Py::from(s(&bdir)));
        assert_eq!(act(&ins, "/api/records/days", "{}").0.at("days"), &Py::List(vec![]));
        assert!(ins.image_bytes(&format!("/records/{a_photo}")).is_none(), "A 의 사진은 B 에서 찾지 않는다");
        let (ok, res) = record_one(&ins);
        assert!(ok);
        let id = res.at("id").as_str().unwrap().to_string();
        assert!(bdir.join(&day).join(format!("{id}.jpg")).is_file() && bdir.join(&day).join("results.jsonl").is_file());
        assert_eq!(snapshot(&a), in_a, "A 의 파일은 하나도 바뀌지 않았다");
        assert_eq!((today_count(&ins), images(&ins)), (1, 1));
        assert!(ins.image_bytes(&format!("/records/{day}/{id}.jpg")).is_some(), "B 의 사진을 준다");
        let listed = act(&ins, &format!("/api/records?date={day}"), "{}").0;
        assert_eq!(listed.at("items").as_list().map(|l| l.len()), Some(1));
        assert_eq!(to_dir(&ins, &bdir).1, 200);
        assert_eq!(today_count(&ins), 1);
        assert_eq!(to_dir(&ins, &a).1, 200);
        assert_eq!((today_count(&ins), images(&ins)), (2, 2));
        assert_eq!(std::fs::read_to_string(b.join("settings.json")).unwrap(), text_a);
        assert!(bdir.join(&day).join(format!("{id}.jpg")).is_file());
        assert_eq!(snapshot(&a), in_a);
        drop(ins);
        std::fs::remove_dir_all(&b).unwrap();
    }

    #[test]
    fn bad_folders_and_busy_are_refused_without_change() {
        let b = base("refuse");
        let a = b.join("A");
        std::fs::create_dir(&a).unwrap();
        let (sf, text_a) = settings(&b, &a);
        let ins = inspector(sf);
        assert!(record_one(&ins).0);
        std::fs::write(b.join("file"), b"x").unwrap();
        for (body, why) in [
            (format!("{{\"dir\": \"{}\"}}", s(&b.join("x/y"))), "두 칸이 없다"),
            (format!("{{\"dir\": \"{}\"}}", s(&b.join("file"))), "파일"),
            ("{\"dir\": \"상대/경로\"}".to_string(), "상대 경로"),
            ("{\"dir\": \"\"}".to_string(), "빈 글"),
            ("{\"dir\": 5}".to_string(), "글이 아니다"),
            ("{}".to_string(), "없다"),
        ] {
            assert_eq!(act(&ins, "/api/records/dir", &body), (err(place::REFUSE_TEXT), 400), "{why}");
        }
        assert!(!b.join("x").exists());
        let held = ins.hold_busy();
        assert_eq!(to_dir(&ins, &b.join("C")), (err(logic::BUSY_TEXT), 409));
        drop(held);
        assert!(!b.join("C").exists());
        assert!(!ins.busy(), "거절한 뒤 검사 중을 쥐고 있지 않다");
        assert_eq!(std::fs::read_to_string(b.join("settings.json")).unwrap(), text_a);
        assert_eq!(today_count(&ins), 1);
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir(b.join("ro")).unwrap();
        std::fs::set_permissions(b.join("ro"), std::fs::Permissions::from_mode(0o555)).unwrap();
        let ro = to_dir(&ins, &b.join("ro"));
        std::fs::set_permissions(b.join("ro"), std::fs::Permissions::from_mode(0o755)).unwrap();
        if unsafe { libc::geteuid() } != 0 {
            assert_eq!(ro, (err(place::REFUSE_TEXT), 400));
        }
        drop(ins);
        std::fs::remove_dir_all(&b).unwrap();
    }

    #[test]
    fn a_settings_file_that_cannot_be_written_keeps_the_old_folder() {
        if unsafe { libc::geteuid() } == 0 {
            eprintln!("건너뜀: root 는 잠근 폴더에도 쓴다");
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let b = base("nosave");
        let (conf, a, c) = (b.join("conf"), b.join("A"), b.join("C"));
        for d in [&conf, &a, &c] {
            std::fs::create_dir(d).unwrap();
        }
        let (sf, text_a) = settings(&conf, &a);
        let ins = inspector(sf);
        assert!(record_one(&ins).0);
        std::fs::set_permissions(&conf, std::fs::Permissions::from_mode(0o555)).unwrap();
        let (reply, code) = to_dir(&ins, &c);
        std::fs::set_permissions(&conf, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(code, 500);
        assert!(reply.at("error").as_str().is_some_and(|e| e.starts_with("설정 파일을 쓰지 못했습니다: [Errno 13]")), "{}", store::dumps(&reply));
        assert_eq!(std::fs::read_to_string(conf.join("settings.json")).unwrap(), text_a);
        assert_eq!(ins.state_now().at("settings").at("records_dir"), &Py::from(s(&a)));
        assert_eq!(today_count(&ins), 1, "A 그대로");
        assert!(record_one(&ins).0);
        assert_eq!(std::fs::read_dir(&c).unwrap().count(), 0, "기록은 A 에 간다");
        assert_eq!(today_count(&ins), 2);
        drop(ins);
        std::fs::remove_dir_all(&b).unwrap();
    }

    #[test]
    fn a_folder_that_appears_later_is_read_like_a_restart() {
        let b = base("appear");
        let a = b.join("USB/기록");
        let (sf, _) = settings(&b, &a);
        let ins = inspector(sf);
        ins.watch_root(0.0);
        assert_eq!((today_count(&ins), images(&ins)), (0, 0));
        std::fs::create_dir(b.join("o")).unwrap();
        let other = inspector(settings(&b.join("o"), &a).0);
        assert!(record_one(&other).0 && record_one(&other).0);
        let unit = other.state_now().at("unit").at("id").clone();
        assert!(!unit.is_null());
        assert_eq!(today_count(&ins), 0, "아직 보지 않았다");
        ins.watch_root(0.5);
        assert_eq!(today_count(&ins), 0, "1초에 한 번만 본다");
        ins.watch_root(1.0);
        assert_eq!((today_count(&ins), images(&ins)), (2, 2), "나타난 폴더의 오늘 기록과 사진");
        assert_eq!(ins.state_now().at("unit").at("id"), &unit, "검사하던 부품 1개를 이어 간다");
        assert_eq!(ins.state_now().at("history").as_list().map(|h| h.len()), Some(2));
        assert!(record_one(&ins).0);
        assert_eq!(today_count(&ins), 3);
        ins.watch_root(2.0);
        assert_eq!(today_count(&ins), 3, "있던 폴더는 다시 읽지 않는다");
        let gone = b.join("USB/기록.뺌");
        std::fs::rename(&a, &gone).unwrap();
        ins.watch_root(3.0);
        std::fs::rename(&gone, &a).unwrap();
        assert!(record_one(&other).0);
        let held = ins.hold_busy();
        ins.watch_root(4.0);
        assert_eq!(today_count(&ins), 3, "검사 중에는 다시 읽지 않는다");
        drop(held);
        ins.watch_root(4.5);
        assert_eq!(today_count(&ins), 3);
        ins.watch_root(5.0);
        assert_eq!(today_count(&ins), 4, "검사가 끝난 뒤에 다시 읽는다");
        assert!(!ins.busy());
        drop((ins, other));
        std::fs::remove_dir_all(&b).unwrap();
    }

    #[test]
    fn a_switch_resets_the_watch() {
        let b = base("watchswitch");
        let (a, c) = (b.join("A"), b.join("C"));
        let (sf, _) = settings(&b, &a);
        let ins = inspector(sf);
        ins.watch_root(0.0);
        assert_eq!(to_dir(&ins, &c).1, 200);
        assert_eq!(*lock(&ins.root_watch), RootWatch::new(&c, true));
        assert!(record_one(&ins).0);
        ins.watch_root(1.0);
        assert_eq!(today_count(&ins), 1);
        assert!(!a.exists(), "앞 폴더는 만들지 않았다");
        drop(ins);
        std::fs::remove_dir_all(&b).unwrap();
    }

    #[test]
    fn a_vanished_folder_shows_the_save_error_and_saves_nowhere_else() {
        if unsafe { libc::geteuid() } == 0 {
            eprintln!("건너뜀: root 는 잠근 폴더에도 쓴다");
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let b = base("vanish");
        let (a, media) = (b.join("A"), b.join("media"));
        std::fs::create_dir(&a).unwrap();
        std::fs::create_dir_all(media.join("USB")).unwrap();
        let (sf, _) = settings(&b, &a);
        let ins = inspector(sf);
        let usb = media.join("USB/기록");
        assert_eq!(to_dir(&ins, &usb).1, 200);
        assert!(record_one(&ins).0);
        std::fs::rename(media.join("USB"), b.join("USB.뺌")).unwrap();
        std::fs::set_permissions(&media, std::fs::Permissions::from_mode(0o555)).unwrap();
        let a_before = snapshot(&a);
        let (ok, res) = record_one(&ins);
        let warn = ins.state_now().at("storage").at("warning").clone();
        let days = act(&ins, "/api/records/days", "{}").0;
        std::fs::set_permissions(&media, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!ok, "기록하지 못했다");
        let want = format!("기록을 저장하지 못했습니다: [Errno 13] Permission denied: '{}'", s(&media.join("USB")));
        assert_eq!(res.at("save_error"), &Py::from(want.as_str()));
        assert_eq!(warn, Py::from(want.as_str()), "저장 공간 알림에 남는다");
        assert_eq!(days.at("days"), &Py::List(vec![]), "기록 탭은 빈 목록");
        assert_eq!(snapshot(&a), a_before, "앞 폴더에 몰래 쓰지 않는다");
        assert_eq!(std::fs::read_dir(&media).unwrap().count(), 0, "뺀 자리에 폴더를 만들지 않는다");
        drop(ins);
        std::fs::remove_dir_all(&b).unwrap();
    }
}
