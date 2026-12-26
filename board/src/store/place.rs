//! 기록 저장 폴더를 바꾸기 전의 검사.
//! 입력: 적은 경로. 출력: 쓸 수 있는 폴더 경로 또는 이유.
//! 경로를 정리하고, 폴더인지 보거나 한 단계만 새로 만들고, 시험 파일을 써 보고 지운다.
//! 파일 동작은 Fs 트레잇으로 받는다.

use std::io::Write;
use std::path::{Path, PathBuf};

pub const REFUSE_TEXT: &str = "쓸 수 없는 폴더";
pub const PATH_MAX: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dir,
    Missing,
    Other,
}

pub trait Fs {
    fn kind(&self, p: &Path) -> Kind;
    fn mkdir(&self, p: &Path) -> std::io::Result<()>;
    fn write_new(&self, p: &Path) -> std::io::Result<()>;
    fn remove_file(&self, p: &Path) -> std::io::Result<()>;
    fn remove_empty_dir(&self, p: &Path) -> std::io::Result<()>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accepted {
    pub dir: PathBuf,
    pub made: bool,
}

pub fn clean(typed: &str, home: &str) -> Option<PathBuf> {
    let p = typed.trim();
    let full = if p == "~" {
        home.to_string()
    } else if let Some(rest) = p.strip_prefix("~/") {
        format!("{}/{rest}", home.trim_end_matches('/'))
    } else {
        p.to_string()
    };
    if !full.starts_with('/') || full.len() > PATH_MAX || full.contains('\0') {
        return None;
    }
    let mut parts: Vec<&str> = vec![];
    for part in full.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            x => parts.push(x),
        }
    }
    Some(PathBuf::from(format!("/{}", parts.join("/"))))
}

pub fn probe_name(pid: u32) -> String {
    format!(".screw-write-test-{pid}")
}

pub fn accept(typed: &str, home: &str, probe: &str, fs: &impl Fs) -> Result<Accepted, &'static str> {
    let dir = clean(typed, home).ok_or(REFUSE_TEXT)?;
    let made = match fs.kind(&dir) {
        Kind::Dir => false,
        Kind::Other => return Err(REFUSE_TEXT),
        Kind::Missing => {
            let up = dir.parent().ok_or(REFUSE_TEXT)?;
            if fs.kind(up) != Kind::Dir {
                return Err(REFUSE_TEXT);
            }
            fs.mkdir(&dir).map_err(|_| REFUSE_TEXT)?;
            true
        }
    };
    let file = dir.join(probe);
    if fs.write_new(&file).is_err() {
        if made {
            let _ = fs.remove_empty_dir(&dir);
        }
        return Err(REFUSE_TEXT);
    }
    fs.remove_file(&file).map_err(|_| REFUSE_TEXT)?;
    Ok(Accepted { dir, made })
}

pub const COMPARING_TEXT: &str = "비교 중";

pub fn switch_refusal(comparing: bool) -> Option<&'static str> {
    comparing.then_some(COMPARING_TEXT)
}

pub struct RealFs;

impl Fs for RealFs {
    fn kind(&self, p: &Path) -> Kind {
        match std::fs::metadata(p) {
            Ok(m) if m.is_dir() => Kind::Dir,
            Ok(_) => Kind::Other,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Kind::Missing,
            Err(_) => Kind::Other,
        }
    }
    fn mkdir(&self, p: &Path) -> std::io::Result<()> {
        std::fs::create_dir(p)
    }
    fn write_new(&self, p: &Path) -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(p)?;
        f.write_all(b"screw-rs write test\n")?;
        f.sync_all()
    }
    fn remove_file(&self, p: &Path) -> std::io::Result<()> {
        std::fs::remove_file(p)
    }
    fn remove_empty_dir(&self, p: &Path) -> std::io::Result<()> {
        std::fs::remove_dir(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_compare_refuses_the_switch() {
        assert_eq!(switch_refusal(true), Some(COMPARING_TEXT));
        assert_eq!(switch_refusal(false), None);
    }
    use std::cell::RefCell;
    use std::collections::BTreeSet;

    #[derive(Default)]
    struct FakeFs {
        dirs: RefCell<BTreeSet<PathBuf>>,
        files: RefCell<BTreeSet<PathBuf>>,
        read_only: BTreeSet<PathBuf>,
        sticky: bool,
        log: RefCell<Vec<String>>,
    }

    impl FakeFs {
        fn with_dirs(dirs: &[&str]) -> FakeFs {
            let f = FakeFs::default();
            f.dirs.borrow_mut().extend(dirs.iter().map(PathBuf::from));
            f
        }
        fn ro(mut self, d: &str) -> FakeFs {
            self.read_only.insert(PathBuf::from(d));
            self
        }
        fn log(&self) -> Vec<String> {
            self.log.borrow().clone()
        }
    }

    impl Fs for FakeFs {
        fn kind(&self, p: &Path) -> Kind {
            if self.dirs.borrow().contains(p) {
                Kind::Dir
            } else if self.files.borrow().contains(p) {
                Kind::Other
            } else {
                Kind::Missing
            }
        }
        fn mkdir(&self, p: &Path) -> std::io::Result<()> {
            self.log.borrow_mut().push(format!("mkdir {}", p.display()));
            let up = p.parent().unwrap();
            if self.read_only.contains(up) || !self.dirs.borrow().contains(up) {
                return Err(std::io::Error::from_raw_os_error(13));
            }
            self.dirs.borrow_mut().insert(p.to_path_buf());
            Ok(())
        }
        fn write_new(&self, p: &Path) -> std::io::Result<()> {
            self.log.borrow_mut().push(format!("write {}", p.display()));
            let up = p.parent().unwrap();
            if self.read_only.contains(up) {
                return Err(std::io::Error::from_raw_os_error(13));
            }
            if !self.files.borrow_mut().insert(p.to_path_buf()) {
                return Err(std::io::Error::from_raw_os_error(17));
            }
            Ok(())
        }
        fn remove_file(&self, p: &Path) -> std::io::Result<()> {
            self.log.borrow_mut().push(format!("rm {}", p.display()));
            if self.sticky {
                return Err(std::io::Error::from_raw_os_error(1));
            }
            self.files.borrow_mut().remove(p);
            Ok(())
        }
        fn remove_empty_dir(&self, p: &Path) -> std::io::Result<()> {
            self.log.borrow_mut().push(format!("rmdir {}", p.display()));
            self.dirs.borrow_mut().remove(p);
            Ok(())
        }
    }

    const P: &str = ".screw-write-test-7";

    #[test]
    fn clean_makes_one_absolute_path() {
        let c = |t: &str| clean(t, "/home/tester").map(|p| p.to_string_lossy().into_owned());
        assert_eq!(c("/media/tester/USB/records").as_deref(), Some("/media/tester/USB/records"));
        assert_eq!(c("  /media//tester/./USB/records/  ").as_deref(), Some("/media/tester/USB/records"));
        assert_eq!(c("/a/b/../c").as_deref(), Some("/a/c"));
        assert_eq!(c("/../..").as_deref(), Some("/"), "맨 위 위는 맨 위");
        assert_eq!(c("~").as_deref(), Some("/home/tester"));
        assert_eq!(c("~/기록").as_deref(), Some("/home/tester/기록"));
        assert_eq!(c("기록"), None, "상대 경로는 받지 않는다 (어디인지 모른다)");
        assert_eq!(c(""), None);
        assert_eq!(c("   "), None);
        assert_eq!(c("~user/x"), None, "다른 사람의 집 폴더 꼴은 모른다");
        assert_eq!(c("/a\0b"), None);
        assert_eq!(c(&format!("/{}", "a".repeat(PATH_MAX))), None, "너무 긴 경로");
        assert_eq!(clean("~/x", "/home/tester/").unwrap(), PathBuf::from("/home/tester/x"));
    }

    #[test]
    fn an_existing_writable_folder_is_taken_and_the_test_file_removed() {
        let fs = FakeFs::with_dirs(&["/", "/media", "/media/tester", "/media/tester/USB"]);
        let got = accept("/media/tester/USB", "/home/tester", P, &fs).unwrap();
        assert_eq!(got, Accepted { dir: PathBuf::from("/media/tester/USB"), made: false });
        assert_eq!(fs.log(), ["write /media/tester/USB/.screw-write-test-7", "rm /media/tester/USB/.screw-write-test-7"]);
        assert!(fs.files.borrow().is_empty(), "시험 파일은 남지 않는다");
    }

    #[test]
    fn only_the_last_missing_part_is_made() {
        let fs = FakeFs::with_dirs(&["/", "/media", "/media/tester", "/media/tester/USB"]);
        let got = accept("/media/tester/USB/기록", "/home/tester", P, &fs).unwrap();
        assert_eq!(got, Accepted { dir: PathBuf::from("/media/tester/USB/기록"), made: true });
        assert_eq!(fs.log()[0], "mkdir /media/tester/USB/기록");
        assert!(fs.dirs.borrow().contains(Path::new("/media/tester/USB/기록")), "만든 폴더는 남는다 (받았다)");
        let fs = FakeFs::with_dirs(&["/", "/media", "/media/tester"]);
        assert_eq!(accept("/media/tester/USB/기록", "/home/tester", P, &fs), Err(REFUSE_TEXT));
        assert!(fs.log().is_empty(), "아무것도 만들지 않는다: {:?}", fs.log());
    }

    #[test]
    fn refused_folders_leave_nothing_behind() {
        let fs = FakeFs::with_dirs(&["/", "/media", "/media/tester"]).ro("/media/tester");
        assert_eq!(accept("/media/tester/새", "/home/tester", P, &fs), Err(REFUSE_TEXT));
        assert!(!fs.dirs.borrow().contains(Path::new("/media/tester/새")));
        let fs = FakeFs::with_dirs(&["/", "/opt"]).ro("/opt");
        assert_eq!(accept("/opt", "/home/tester", P, &fs), Err(REFUSE_TEXT));
        assert_eq!(fs.log(), ["write /opt/.screw-write-test-7"]);
        assert!(fs.dirs.borrow().contains(Path::new("/opt")), "있던 폴더는 그대로");
        let fs = FakeFs::with_dirs(&["/", "/home"]);
        fs.files.borrow_mut().insert(PathBuf::from("/home/a.txt"));
        assert_eq!(accept("/home/a.txt", "/home/tester", P, &fs), Err(REFUSE_TEXT));
        assert!(fs.log().is_empty());
        assert_eq!(accept("records", "/home/tester", P, &FakeFs::with_dirs(&["/"])), Err(REFUSE_TEXT));
    }

    #[test]
    fn a_made_folder_that_cannot_be_written_is_taken_back() {
        struct NoWrite(FakeFs);
        impl Fs for NoWrite {
            fn kind(&self, p: &Path) -> Kind {
                self.0.kind(p)
            }
            fn mkdir(&self, p: &Path) -> std::io::Result<()> {
                self.0.mkdir(p)
            }
            fn write_new(&self, p: &Path) -> std::io::Result<()> {
                self.0.log.borrow_mut().push(format!("write {}", p.display()));
                Err(std::io::Error::from_raw_os_error(30))
            }
            fn remove_file(&self, p: &Path) -> std::io::Result<()> {
                self.0.remove_file(p)
            }
            fn remove_empty_dir(&self, p: &Path) -> std::io::Result<()> {
                self.0.remove_empty_dir(p)
            }
        }
        let fs = NoWrite(FakeFs::with_dirs(&["/", "/mnt"]));
        assert_eq!(accept("/mnt/r", "/home/tester", P, &fs), Err(REFUSE_TEXT));
        assert_eq!(fs.0.log(), ["mkdir /mnt/r", "write /mnt/r/.screw-write-test-7", "rmdir /mnt/r"]);
        assert!(!fs.0.dirs.borrow().contains(Path::new("/mnt/r")));
    }

    #[test]
    fn a_test_file_that_cannot_be_removed_refuses() {
        let fs = FakeFs { sticky: true, ..FakeFs::with_dirs(&["/", "/mnt"]) };
        assert_eq!(accept("/mnt", "/home/tester", P, &fs), Err(REFUSE_TEXT));
        let fs = FakeFs::with_dirs(&["/", "/mnt"]);
        fs.files.borrow_mut().insert(PathBuf::from("/mnt/.screw-write-test-7"));
        assert_eq!(accept("/mnt", "/home/tester", P, &fs), Err(REFUSE_TEXT));
        assert!(fs.files.borrow().contains(Path::new("/mnt/.screw-write-test-7")), "남의 파일은 지우지 않는다");
    }

    #[test]
    fn real_disk_in_a_scratch_folder() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("screw_place_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("ok")).unwrap();
        let s = |p: &Path| p.to_string_lossy().into_owned();
        let probe = probe_name(std::process::id());
        assert_eq!(accept(&s(&base.join("ok")), "/", &probe, &RealFs).unwrap().made, false);
        assert_eq!(std::fs::read_dir(base.join("ok")).unwrap().count(), 0, "시험 파일은 남지 않는다");
        assert_eq!(accept(&s(&base.join("new")), "/", &probe, &RealFs).unwrap().made, true);
        assert!(base.join("new").is_dir());
        assert_eq!(accept(&s(&base.join("x/y")), "/", &probe, &RealFs), Err(REFUSE_TEXT), "두 칸은 만들지 않는다");
        assert!(!base.join("x").exists());
        std::fs::write(base.join("f"), b"x").unwrap();
        assert_eq!(accept(&s(&base.join("f")), "/", &probe, &RealFs), Err(REFUSE_TEXT));
        std::fs::create_dir(base.join("ro")).unwrap();
        std::fs::set_permissions(base.join("ro"), std::fs::Permissions::from_mode(0o555)).unwrap();
        let ro = accept(&s(&base.join("ro")), "/", &probe, &RealFs);
        let ro_new = accept(&s(&base.join("ro/new")), "/", &probe, &RealFs);
        std::fs::set_permissions(base.join("ro"), std::fs::Permissions::from_mode(0o755)).unwrap();
        if unsafe { libc::geteuid() } != 0 {
            assert_eq!(ro, Err(REFUSE_TEXT));
            assert_eq!(ro_new, Err(REFUSE_TEXT));
            assert!(!base.join("ro/new").exists());
        }
        std::fs::remove_dir_all(&base).unwrap();
    }
}
