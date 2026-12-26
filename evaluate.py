"""모델을 채점한다.
  python evaluate.py                                    weights/의 단계별 모델과 results/의 모델을 공개 테스트 65장으로
  python evaluate.py 모델.pt [모델.pt ...]              고른 모델만
  python evaluate.py --images 폴더 --labels 폴더 [모델.pt ...]   자기 사진으로 (학습에 쓰지 않은 사진이어야 한다)

mAP50은 0~1이고 높을수록 좋다. '찾음/잘못된 인식'은 신뢰도 0.15 이상 박스의 중심이 정답 박스 안에 드는지로 센다.
.pt는 여는 것만으로 안에 든 코드가 실행될 수 있다. 직접 만들었거나 믿는 파일만 쓴다.
"""
import argparse, json, shutil, sys
from pathlib import Path
import cv2, numpy as np
from PIL import Image, ImageOps

HERE = Path(__file__).resolve().parent
CONF, IMAGES = 0.15, {".jpg", ".jpeg", ".png", ".bmp", ".webp"}


def photo(p):
    return cv2.cvtColor(np.asarray(ImageOps.exif_transpose(Image.open(p)).convert("RGB")), cv2.COLOR_RGB2BGR)


def photos(folder):
    """폴더의 사진 목록. 지원하지 않는 형식이 섞여 있으면 말없이 빼지 않고 멈춘다."""
    files = sorted(p for p in folder.iterdir() if p.is_file() and not p.name.startswith("."))
    bad = [p.name for p in files if p.suffix.lower() not in IMAGES]
    if bad: sys.exit(f"{folder}: 쓸 수 없는 형식입니다: {', '.join(bad[:5])}. jpg, png, bmp, webp로 바꿔 넣으세요")
    return files


def read_labels(label):
    """[(중심x, 중심y, 폭, 높이)]. 형식이 틀리면 파일 이름과 줄 번호를 알리고 멈춘다."""
    if not label.exists(): sys.exit(f"라벨이 없습니다: {label}. 나사가 없는 사진이면 빈 파일을 만드세요")
    rows = []
    for i, line in enumerate(label.read_text(encoding="utf-8-sig").splitlines(), 1):
        if not line.strip(): continue
        try:
            c, *v = line.split(); v = [float(x) for x in v]
            if c != "0" or len(v) != 4 or not all(0 <= x <= 1 for x in v) or not (v[2] > 0 and v[3] > 0): raise ValueError
        except ValueError: sys.exit(f"{label} {i}번째 줄: '0 중심x 중심y 폭 높이'(0~1)여야 합니다")
        rows.append(v)
    return rows


def truth(label, w, h):
    rows = read_labels(label)
    return [((x - a / 2) * w, (y - b / 2) * h, (x + a / 2) * w, (y + b / 2) * h) for x, y, a, b in rows]


def keep_best(dets):
    """[(중심x, 중심y, 반지름, 신뢰도)] 에서 같은 나사의 겹친 박스는 신뢰도 높은 것 하나만."""
    keep = []
    for d in sorted(dets, key=lambda d: -d[3]):
        if all(np.hypot(d[0] - k[0], d[1] - k[1]) > 1.5 * k[2] for k in keep): keep.append(d)
    return keep


def count(dets, boxes):
    """(찾은 나사, 정답 수, 잘못된 인식)"""
    left, hits = list(boxes), 0
    for d in dets:
        k = next((j for j, (x0, y0, x1, y1) in enumerate(left) if x0 <= d[0] <= x1 and y0 <= d[1] <= y1), None)
        if k is not None: left.pop(k); hits += 1
    return hits, len(boxes), len(dets) - hits


def score(weights, images, labels, imgsz):
    from ultralytics import YOLO
    m = YOLO(str(weights)); work = HERE / "work/eval"; shutil.rmtree(work, ignore_errors=True); total = np.zeros(3, int)
    for k in ("images", "labels"): (work / k / "test").mkdir(parents=True)          # 원본 폴더에 캐시를 남기지 않게 복사해서 잰다
    files = photos(images)
    if not files: sys.exit(f"사진이 없습니다: {images}")
    for p in files:
        lab = labels / (p.stem + ".txt"); read_labels(lab)
        shutil.copy(p, work / "images/test"); shutil.copy(lab, work / "labels/test"); img = photo(p)
        b = m.predict(img, imgsz=imgsz, conf=CONF, device="cpu", verbose=False)[0].boxes
        total += count(keep_best([(x, y, (w + h) / 4, c) for (x, y, w, h), c in zip(b.xywh.tolist(), b.conf.tolist())]), truth(lab, img.shape[1], img.shape[0]))
    (work / "data.yaml").write_text(f"path: {json.dumps(str(work), ensure_ascii=False)}\ntrain: images/test\nval: images/test\ntest: images/test\nnames:\n  0: screw\n", encoding="utf-8")
    r = m.val(data=str(work / "data.yaml"), split="test", imgsz=imgsz, single_cls=True, device="cpu", verbose=False, plots=False, project=str(HERE / "work"), name="val", exist_ok=True)
    shutil.rmtree(work); return r.box.map50, r.box.map, total


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("models", nargs="*", type=Path); ap.add_argument("--images", type=Path); ap.add_argument("--labels", type=Path); ap.add_argument("--imgsz", type=int, default=640); a = ap.parse_args()
    if bool(a.images) != bool(a.labels): ap.error("--images와 --labels를 함께 주세요")
    images, labels = a.images or HERE / "data/public/images/test", a.labels or HERE / "data/public/labels/test"
    if not images.exists(): sys.exit(f"사진 폴더가 없습니다: {images}. 공개 테스트는 python prepare_data.py로 만듭니다")
    models = a.models or sorted((HERE / "weights").glob("stage*.pt")) + [d.parent / "weights/best.pt" for d in sorted((HERE / "results").glob("*/done.json"))]
    gone = [str(w) for w in models if not w.exists()]
    if gone: sys.exit(f"모델 파일이 없습니다: {', '.join(gone)}")
    rows = [(str(w), *score(w, images, labels, a.imgsz)) for w in models]
    print(f"\n{'모델':44s} mAP50  mAP50-95  찾음/정답 잘못된 인식")
    for w, m50, m, (f, n, x) in rows: print(f"{w.replace(str(HERE) + '/', ''):44s} {m50:.3f}  {m:.3f}     {f}/{n} {x}")
