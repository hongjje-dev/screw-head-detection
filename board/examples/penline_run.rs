//! 펜 선 읽기(penline)를 여러 사진에 돌려 보는 도구.
//! 입력: 한 줄에 사진 경로와 나사 원(x, y, r)이 있는 jsonl. 출력: 결과 jsonl 과 걸린 시간.
//! parts 로 부르면 단계마다의 시간을 적는다.

use screw_rs::cv::{self, Image};
use screw_rs::penline::{self, centre, prep::Prep, single};
use serde_json::{Value, json};
use std::io::Write;
use std::time::Instant;

fn summary(ms: &[f64]) -> Option<(usize, f64, f64, f64, f64)> {
    if ms.is_empty() {
        return None;
    }
    let mut v = ms.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    Some((v.len(), v.iter().sum::<f64>() / v.len() as f64, at(0.5), at(0.95), v[v.len() - 1]))
}

fn run(index: &str, out: &str, repeat: usize) -> Result<(), String> {
    let text = std::fs::read_to_string(index).map_err(|e| format!("{index}: {e}"))?;
    let mut fo = std::io::BufWriter::new(std::fs::File::create(out).map_err(|e| format!("{out}: {e}"))?);
    let mut cached: Option<(String, Image)> = None;
    let mut times: [[Vec<f64>; 2]; 2] = Default::default();
    let mut n = 0usize;
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let row: Value = serde_json::from_str(line).map_err(|e| format!("{index}: {e}"))?;
        let frame = row["frame"].as_str().ok_or("줄에 frame 이 없습니다")?.to_string();
        if cached.as_ref().is_none_or(|(p, _)| *p != frame) {
            cached = Some((frame.clone(), cv::imread(&frame)?));
        }
        let Some((_, img)) = cached.as_ref() else { continue };
        let num = |k: &str| row[k].as_f64().ok_or(format!("줄에 {k} 가 없습니다"));
        let (x, y, r) = (num("x")?, num("y")?, num("r")?);
        let mut first = None;
        let mut took = 0.0;
        for i in 0..repeat.max(1) {
            let t0 = Instant::now();
            let rd = std::hint::black_box(penline::read(std::hint::black_box(img), x, y, r));
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            times[(r >= 30.0) as usize][(rd.status == penline::LineStatus::None) as usize].push(ms);
            if i == 0 {
                (first, took) = (Some(rd), ms);
            }
        }
        let Some(rd) = first else { continue };
        let o = json!({
            "id": row["id"], "screw": row["screw"], "split": row["split"], "usable": row["usable"], "band": row["band"], "brightness": row["brightness"],
            "status": rd.status.text(), "turn": rd.turn, "head_axis": rd.head_axis, "body_axis": rd.body_axis, "quality": rd.quality,
            "spread": rd.spread, "qmin": rd.qmin, "shift": [rd.shift.0, rd.shift.1], "round": rd.round, "why": rd.why, "grey": rd.grey, "ms": took,
        });
        writeln!(fo, "{o}").map_err(|e| format!("{out}: {e}"))?;
        n += 1;
    }
    fo.flush().map_err(|e| format!("{out}: {e}"))?;
    println!("{n} 줄을 읽어 {out} 에 적었습니다 (줄마다 {} 번 읽음)", repeat.max(1));
    for (size, name) in [(0, "작은 나사 (r < 30)"), (1, "큰 나사 (r >= 30)")] {
        let all: Vec<f64> = times[size].iter().flatten().copied().collect();
        for (label, v) in [("모두", &all), ("각도를 낸 것", &times[size][0]), ("못 읽은 것", &times[size][1])] {
            if let Some((cnt, mean, med, p95, worst)) = summary(v) {
                println!("{name} {label}: {cnt} 번, 평균 {mean:.3} ms, 가운데값 {med:.3}, 95 % {p95:.3}, 가장 느린 것 {worst:.3}");
            }
        }
    }
    Ok(())
}

const PARTS: [(&str, f64); 5] = [("가운데 다듬기", 1.0), ("자르고 줄이고 흐리기", 1.0), ("둥근 격자", 5.0), ("머리 선", 9.0), ("몸체 선", 9.0)];

fn parts(img: &Image, x: f64, y: f64, r: f64) -> Option<[f64; 5]> {
    use std::hint::black_box as bb;
    const REP: usize = 5;
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0 / REP as f64;
    let t = Instant::now();
    let mut c = (x, y, 0.0);
    for _ in 0..REP {
        c = bb(centre::refined(bb(img), x, y, r));
    }
    let t_centre = ms(t);
    let (cx, cy) = (c.0, c.1);
    let t = Instant::now();
    let mut p = None;
    for _ in 0..REP {
        p = bb(Prep::new(bb(img), cx, cy, r));
    }
    let t_prep = ms(t);
    let p = p?;
    let t = Instant::now();
    let mut b = p.polar(cx, cy);
    for _ in 1..REP {
        b = bb(p.polar(bb(cx), cy));
    }
    let t_polar = ms(t);
    let t = Instant::now();
    let mut head = None;
    for _ in 0..REP {
        let win = single::head_window(&p, bb(cx), cy, r);
        let g: Vec<f32> = (0..win.w * win.h).map(|q| p.g[(win.i0 + q / win.w) * p.w + win.j0 + q % win.w]).collect();
        head = bb(single::head_line(&win, &g, p.noise, p.k, r, 1.0).ok());
    }
    let t_head = ms(t);
    let head_off = head.map_or(0.0, |h| single::offset(&h.fit) / r);
    let t = Instant::now();
    for _ in 0..REP {
        let _ = bb(single::body_ring(bb(&b), p.k, r));
        let _ = bb(single::body_line(&b, p.noise, p.k, r, 1.0, head_off));
    }
    Some([t_centre, t_prep, t_polar, t_head, ms(t)])
}

fn run_parts(index: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(index).map_err(|e| format!("{index}: {e}"))?;
    let mut cached: Option<(String, Image)> = None;
    let mut sums = [[0.0f64; 5]; 2];
    let mut counts = [0usize; 2];
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let row: Value = serde_json::from_str(line).map_err(|e| format!("{index}: {e}"))?;
        let frame = row["frame"].as_str().ok_or("줄에 frame 이 없습니다")?.to_string();
        if cached.as_ref().is_none_or(|(p, _)| *p != frame) {
            cached = Some((frame.clone(), cv::imread(&frame)?));
        }
        let Some((_, img)) = cached.as_ref() else { continue };
        let num = |k: &str| row[k].as_f64().ok_or(format!("줄에 {k} 가 없습니다"));
        let (x, y, r) = (num("x")?, num("y")?, num("r")?);
        if let Some(t) = parts(img, x, y, r) {
            let size = (r >= 30.0) as usize;
            counts[size] += 1;
            sums[size].iter_mut().zip(t).for_each(|(s, v)| *s += v);
        }
    }
    for (size, name) in [(0, "작은 나사 (r < 30)"), (1, "큰 나사 (r >= 30)")] {
        if counts[size] == 0 {
            continue;
        }
        let mean = sums[size].map(|s| s / counts[size] as f64);
        let total: f64 = mean.iter().zip(PARTS).map(|(m, (_, n))| m * n).sum();
        println!("{name}: {} 개, 단계를 더한 한 번의 읽기 {total:.3} ms", counts[size]);
        for (m, (part, n)) in mean.iter().zip(PARTS) {
            println!("   {part}: 한 번 {m:.3} ms x {n} = {:.3} ms ({:.0} %)", m * n, 100.0 * m * n / total);
        }
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let (Some("parts"), Some(index), 2) = (args.first().map(String::as_str), args.get(1), args.len()) {
        if let Err(e) = run_parts(index) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    let (Some(index), Some(out)) = (args.first(), args.get(1)) else {
        eprintln!("쓰는 법: penline_run <index.jsonl> <적을 파일.jsonl> [되풀이 횟수]   |   penline_run parts <index.jsonl>");
        std::process::exit(2);
    };
    let repeat = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    if let Err(e) = run(index, out, repeat) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_gives_count_mean_median_p95_worst() {
        assert_eq!(summary(&[]), None);
        assert_eq!(summary(&[3.0, 1.0, 2.0]), Some((3, 2.0, 2.0, 3.0, 3.0)));
        let v: Vec<f64> = (1..=100).map(|i| i as f64).collect();
        assert_eq!(summary(&v), Some((100, 50.5, 51.0, 95.0, 100.0)));
    }
}
