"""나사 머리를 찾는 YOLO26n을 세 단계로 학습한다.
  python train.py stage1 stage2          공개 데이터만으로 되는 두 단계
  python train.py stage3                 data/private/ 에 넣은 자기 사진을 더해 학습
옵션: --device 0 (엔비디아 GPU), --seed 1, --repeat 10 (자기 사진 반복 횟수), --epochs 1 (돌아가는지만 보는 시험), --from-weights (앞 단계로 weights/의 모델을 씀)
결과: results/<단계>/weights/best.pt. 앞 단계를 직접 학습했으면 그 결과에서, 아니면 weights/에 든 모델에서 출발한다.
"""
import argparse, json, shutil, subprocess, sys, time
from pathlib import Path
from evaluate import photos, read_labels

HERE = Path(__file__).resolve().parent
PUBLIC, PRIVATE, WEIGHTS, RESULTS, WORK = HERE / "data/public", HERE / "data/private", HERE / "weights", HERE / "results", HERE / "work"
# 단계: (출발, epoch, 모자이크를 끄는 마지막 epoch 수)
STAGES = {"stage1": ("yolo26n", 30, 10), "stage2": ("stage1", 12, 5), "stage3": ("stage2", 12, 5)}


def public(split, only=None):
    return [(p, PUBLIC / "labels" / split / (p.stem + ".txt"), p.name) for p in photos(PUBLIC / "images" / split)
            if only is None or p.name in only]


def private(repeat):
    imgs = photos(PRIVATE / "images")
    for p in imgs: read_labels(PRIVATE / "labels" / (p.stem + ".txt"))
    return imgs, [(p, PRIVATE / "labels" / (p.stem + ".txt"), f"own{k}_{p.name}") for k in range(repeat) for p in imgs]


def finished(stage):
    """끝까지 학습한 결과면 그 설정, 아니면 None."""
    f = RESULTS / stage / "done.json"
    return json.loads(f.read_text()) if f.exists() else None


def train(stage, a):
    start, epochs, close = STAGES[stage]; out = RESULTS / stage
    before = finished(start); first = WEIGHTS / f"{start}.pt"
    if before and not a.from_weights:
        if before["epochs"] < STAGES[start][1] and not a.epochs:
            sys.exit(f"results/{start}은 {before['epochs']} epoch만 돌린 시험 결과라 출발점으로 쓰지 않습니다. 폴더를 지우고 다시 학습하거나 --from-weights를 붙이세요")
        first = RESULTS / start / "weights/best.pt"
    want = dict(epochs=a.epochs or epochs, seed=a.seed, start=str(first.relative_to(HERE)), **(dict(repeat=a.repeat) if stage == "stage3" else {}))
    if old := finished(stage):
        diff = [f"{k} {old.get(k)} → {v}" for k, v in want.items() if old.get(k) != v]
        if diff: sys.exit(f"results/{stage}에 다른 설정으로 끝낸 결과가 있습니다 ({', '.join(diff)}). 폴더를 옮기거나 지우고 다시 실행하세요")
        print(f"[{stage}] 이미 끝남: {out}"); return
    if not (PUBLIC / "stage1.txt").exists(): sys.exit("공개 데이터가 없습니다. 먼저: python prepare_data.py")
    items = public("train", set((PUBLIC / "stage1.txt").read_text(encoding="utf-8").split("\n")) if stage == "stage1" else None)
    if stage == "stage3":
        own, extra = private(a.repeat)
        if not own: sys.exit("data/private/images 에 사진이 없습니다. 넣는 방법은 data/private/README.md")
        items += extra
    if out.exists(): print(f"[{stage}] 중간에 끊긴 결과를 지우고 처음부터 다시 합니다: {out}", flush=True)
    data = WORK / stage; shutil.rmtree(data, ignore_errors=True); shutil.rmtree(out, ignore_errors=True)
    for split, rows in (("train", items), ("val", public("val")), ("test", public("test"))):
        for k in ("images", "labels"): (data / k / split).mkdir(parents=True)
        for img, lab, name in rows: shutil.copy(img, data / "images" / split / name); shutil.copy(lab, data / "labels" / split / (Path(name).stem + ".txt"))
    (data / "data.yaml").write_text(f"path: {json.dumps(str(data), ensure_ascii=False)}\ntrain: images/train\nval: images/val\ntest: images/test\nnames:\n  0: screw\n", encoding="utf-8")
    cfg = dict(epochs=a.epochs or epochs, close_mosaic=close, imgsz=640, batch=16, single_cls=True, deterministic=True, seed=a.seed, device=a.device)
    print(f"[{stage}] 출발 {first.relative_to(HERE)}, 학습 사진 {len(items)}장, {cfg['epochs']} epoch", flush=True)
    from ultralytics import YOLO
    t = time.perf_counter()
    YOLO(str(first)).train(data=str(data / "data.yaml"), project=str(RESULTS), name=stage, exist_ok=True, plots=False, verbose=False, **cfg)
    shutil.rmtree(data, ignore_errors=True); minutes = round((time.perf_counter() - t) / 60, 1)
    (out / "done.json").write_text(json.dumps(dict(stage=stage, train_images=len(items), minutes=minutes, **{**cfg, **want})) + "\n")
    print(f"[{stage}] 끝, {minutes}분 → results/{stage}/weights/best.pt", flush=True)


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("stages", nargs="+", choices=list(STAGES)); ap.add_argument("--device", default="cpu"); ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--repeat", type=int, default=10); ap.add_argument("--epochs", type=int); ap.add_argument("--from-weights", action="store_true"); a = ap.parse_args()
    if len(a.stages) == 1: train(a.stages[0], a)
    else:                                                               # 한 프로그램에서 이어서 학습하면 앞 단계의 상태가 섞여 결과가 달라진다. 단계마다 새로 띄운다
        options = ["--device", a.device, "--seed", str(a.seed), "--repeat", str(a.repeat)] + (["--epochs", str(a.epochs)] if a.epochs else []) + (["--from-weights"] if a.from_weights else [])
        for s in STAGES:
            if s in a.stages and (code := subprocess.run([sys.executable, __file__, s, *options]).returncode): sys.exit(code)
