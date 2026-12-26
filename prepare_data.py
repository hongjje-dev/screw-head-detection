"""공개 데이터 두 가지를 내려받아 학습용 폴더 data/public/ 을 만든다. 나사와 볼트를 모두 한 종류(0번 screw)로 합친다.
  python prepare_data.py               내려받기(약 520MB)부터
  python prepare_data.py --raw 폴더    이미 받은 묶음을 쓸 때 (폴더/rf100.tar, 폴더/npubolt.zip)

결과: 학습 477장(RF100 256 + NPU-BOLT 221), 검증 49장, 테스트 65장. 1단계에 쓰는 256장은 data/public/stage1.txt에 적는다.
"""
import argparse, hashlib, json, re, shutil, sys, tarfile, urllib.request, zipfile
import xml.etree.ElementTree as ET
from collections import defaultdict
from pathlib import Path
from PIL import Image

HERE = Path(__file__).resolve().parent
OUT = HERE / "data/public"
SOURCES = {
    "rf100.tar": ("https://huggingface.co/datasets/LibreYOLO/rf100-vl/resolve/1987e22ed542539fb3d0b8a3456455c2725079a1/screwdetectclassification.tar",
                  "70f726ecc54bd96c0f1886757ac1a140c733ecf5547306cd7b632a4df19de961"),
    "npubolt.zip": ("https://www.kaggle.com/api/v1/datasets/download/yartinz/npu-bolt",
                    "8a9413a7615e2954db49d42510b802a2ecb26358df5b81400761f66d87de7e07"),
}
EXPECT = {"train": 477, "val": 49, "test": 65}

# RF100: 원래 분할은 연속으로 찍은 사진을 무작위로 섞어, 테스트 37장 중 13장이 학습 사진과 거의 같다(64x64로 줄인 사진의 상관 0.98 초과).
# 그래서 촬영 순서대로, 장면이 바뀌는 곳에서만 다시 나눈다. 다른 날 찍은 16장은 학습에만 쓴다.
SESSION = "23_02_06"
SPLITS = [(1, 198, "train"), (199, 258, "val"), (259, 300, "train"), (301, 365, "test")]
# NPU-BOLT: 저자가 직접 만든 사진(AUT)과 3D 그림(CAD)만 쓴다. WEB은 인터넷에서 모은 남의 사진이라 뺀다.
# 라벨은 머리(bolt_a), 너트(bolt_b), 흐린 볼트(vague)를 1종으로 합친다. 옆모습(bolt_c) 49개는 라벨만 빼고 사진은 남긴다.
OWN, KEEP, MAX_SIDE = ("AUT-", "CAD-"), {"bolt_a", "bolt_b", "vague"}, 1280


def fetch(name, raw):
    url, sha = SOURCES[name]; path = raw / name
    if not path.exists():
        raw.mkdir(parents=True, exist_ok=True); print(f"내려받는 중: {url}", flush=True)
        part = path.with_name(name + ".part"); urllib.request.urlretrieve(url, part); part.rename(path)
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""): h.update(chunk)
    if h.hexdigest() != sha: sys.exit(f"{path}의 해시가 다릅니다. 지우고 다시 받아도 다르면 원본이 바뀐 것입니다")
    return path


def yolo(x0, y0, x1, y1, w, h):
    """픽셀 모서리 → (중심x, 중심y, 폭, 높이) 0~1. 사진 밖은 자르고, 넓이가 없으면 None."""
    x0, y0, x1, y1 = max(0.0, x0), max(0.0, y0), min(float(w), x1), min(float(h), y1)
    return None if x1 <= x0 or y1 <= y0 else ((x0 + x1) / 2 / w, (y0 + y1) / 2 / h, (x1 - x0) / w, (y1 - y0) / h)


def write(image, split, boxes, max_side=None):
    img, lab = OUT / "images" / split / image.name, OUT / "labels" / split / (image.stem + ".txt")
    img.parent.mkdir(parents=True, exist_ok=True); lab.parent.mkdir(parents=True, exist_ok=True)
    if max_side:
        with Image.open(image) as im:
            s = min(1.0, max_side / max(im.size)); im.convert("RGB").resize((round(im.width * s), round(im.height * s)), Image.LANCZOS).save(img, quality=92)
    else: shutil.copy(image, img)
    lab.write_text("".join("0 {:.6f} {:.6f} {:.6f} {:.6f}\n".format(*b) for b in boxes if b))


def rf100(root):
    names = []
    for part in ("train", "valid", "test"):
        coco = json.loads((root / part / "_annotations.coco.json").read_text()); anns = defaultdict(list)
        for a in coco["annotations"]: anns[a["image_id"]].append(a["bbox"])
        for im in coco["images"]:
            m = re.match(r"(.+?)_(\d+)_Color_png\.rf\.[0-9a-f]+\.jpg$", im["file_name"])
            split = "train" if m[1] != SESSION else next(s for a, b, s in SPLITS if a <= int(m[2]) <= b)
            write(root / part / im["file_name"], split, [yolo(x, y, x + w, y + h, im["width"], im["height"]) for x, y, w, h in anns[im["id"]]])
            if split == "train": names.append(im["file_name"])
    (OUT / "stage1.txt").write_text("\n".join(sorted(names)) + "\n", encoding="utf-8")


def npubolt(root):
    for xml in sorted((root / "Annotations").glob("*.xml")):
        if not xml.stem.startswith(OWN): continue
        a = ET.parse(xml).getroot(); w, h = int(a.findtext("size/width")), int(a.findtext("size/height"))
        boxes = [yolo(*(float(o.findtext(f"bndbox/{k}")) for k in ("xmin", "ymin", "xmax", "ymax")), w, h) for o in a.findall("object") if o.findtext("name") in KEEP]
        write(root / "JPEGImages" / (xml.stem + ".jpg"), "train", boxes, MAX_SIDE)


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter); ap.add_argument("--raw", type=Path, default=HERE / "data/raw"); a = ap.parse_args()
    if sys.version_info < (3, 11, 4): sys.exit("파이썬 3.11.4 이상이 필요합니다")
    tar, zipped = fetch("rf100.tar", a.raw), fetch("npubolt.zip", a.raw)
    tmp = HERE / "data/unpacked"; shutil.rmtree(tmp, ignore_errors=True)
    with tarfile.open(tar) as t: t.extractall(tmp, filter="data")
    with zipfile.ZipFile(zipped) as z: z.extractall(tmp, [n for n in z.namelist() if Path(n).name.startswith(OWN) and ".." not in n])
    shutil.rmtree(OUT, ignore_errors=True); OUT.mkdir(parents=True); shutil.copy(tmp / "screwdetectclassification/README.dataset.txt", OUT / "RF100_README.txt")
    rf100(tmp / "screwdetectclassification"); npubolt(tmp / "VOCFormat"); shutil.rmtree(tmp)
    got = {s: len(list((OUT / "images" / s).iterdir())) for s in EXPECT}
    print("사진 수", got); sys.exit(0 if got == EXPECT else f"기준과 다릅니다: {EXPECT}")
