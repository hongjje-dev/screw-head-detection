""".pt 모델을 .onnx와 RK3568 NPU용 .rknn으로 바꾸고, 바꾸기 전후의 결과를 같은 사진으로 비교한다. 컨테이너 안에서 돈다.
비교할 때는 내보낸 .rknn을 읽지 않고, 같은 .onnx를 같은 설정으로 다시 변환해 시뮬레이터로 돌린다.
.pt는 직접 만들었거나 믿는 파일만 쓴다.
  convert.py weights/stage3.pt [--size 800 608]
결과: results/convert/ 에 .onnx, .rknn, .json(입력 크기). 끝 코드 0 = 공개 테스트에서 찾은 수와 잘못된 인식 수가 같음, 2 = 다름
입력은 세로 800 x 가로 608, 16비트 소수(FP16)가 기본이다. 8비트(INT8) 변환은 다루지 않는다.
"""
import argparse, json, shutil, subprocess, sys
from pathlib import Path
import cv2, numpy as np

ROOT = Path(__file__).resolve().parents[1]; sys.path.insert(0, str(ROOT))
from clean_weights import clean
from evaluate import CONF, count, keep_best, photo, truth
BUILD = """
import sys
from rknn.api import RKNN
r = RKNN(verbose=False); r.config(mean_values=[[0, 0, 0]], std_values=[[255, 255, 255]], target_platform='rk3568')
assert r.load_onnx(model=sys.argv[1]) == 0 and r.build(do_quantization=False) == 0 and r.export_rknn(sys.argv[2]) == 0
print('BUILD_OK')
"""


def letterbox(img, H, W):
    h, w = img.shape[:2]; s = min(H / h, W / w); nh, nw = round(h * s), round(w * s); top, left = (H - nh) // 2, (W - nw) // 2
    out = np.full((H, W, 3), 114, np.uint8); out[top:top + nh, left:left + nw] = cv2.resize(img, (nw, nh)); return out, s, left, top


def decode(raw, s, left, top):
    """모델 출력 [1, 5, N] → 원본 사진의 [(중심x, 중심y, 반지름, 신뢰도)]"""
    p = np.asarray(raw).reshape(5, -1).T; p = p[p[:, 4] >= CONF]
    if not len(p): return []
    b = np.stack([p[:, 0] - p[:, 2] / 2, p[:, 1] - p[:, 3] / 2, p[:, 2], p[:, 3]], 1)
    k = np.array(cv2.dnn.NMSBoxes(b.tolist(), p[:, 4].tolist(), CONF, 0.7)).flatten()
    return keep_best([((p[i, 0] - left) / s, (p[i, 1] - top) / s, (p[i, 2] + p[i, 3]) / 4 / s, float(p[i, 4])) for i in k])


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("model", type=Path); ap.add_argument("--size", nargs=2, type=int, default=[800, 608], metavar=("세로", "가로")); a = ap.parse_args(); H, W = a.size
    src = ROOT / a.model; name = src.parent.parent.name if src.stem in ("best", "last") else src.stem
    images = ROOT / "data/public/images/test"
    if not src.exists(): sys.exit(f"모델이 없습니다: {src}")
    if not images.exists(): sys.exit("비교할 공개 테스트 사진이 없습니다. 먼저: python prepare_data.py")
    out = ROOT / "results/convert"; out.mkdir(parents=True, exist_ok=True)
    pt, onnx, rknn = out / f"{name}.pt", out / f"{name}-{H}x{W}.onnx", out / f"{name}-{H}x{W}-fp16.rknn"
    from ultralytics import YOLO
    clean(src, pt)                                                       # 경로를 지운 사본으로 내보내야 .onnx 설명란에 경로가 남지 않는다
    Path(YOLO(str(pt)).export(format="onnx", imgsz=[H, W], simplify=True, opset=19)).replace(onnx); pt.unlink()
    p = subprocess.run([sys.executable, "-c", BUILD, str(onnx), str(rknn)], capture_output=True, text=True); log = p.stdout + p.stderr
    if "BUILD_OK" not in log: sys.exit("변환 실패:\n" + log[-2000:])
    rknn.with_suffix(".json").write_text(json.dumps(dict(imgsz=[H, W])) + "\n")
    import onnxruntime as ort
    from rknn.api import RKNN
    sess = ort.InferenceSession(str(onnx), providers=["CPUExecutionProvider"]); inp = sess.get_inputs()[0].name
    r = RKNN(verbose=False); r.config(mean_values=[[0, 0, 0]], std_values=[[255, 255, 255]], target_platform="rk3568")
    assert r.load_onnx(model=str(onnx)) == 0 and r.build(do_quantization=False) == 0 and r.init_runtime() == 0
    total = {"onnx": np.zeros(3, int), "rknn": np.zeros(3, int)}; files = sorted(images.glob("*.jpg"))
    for f in files:
        img = photo(f); x, *geo = letterbox(img, H, W); rgb = cv2.cvtColor(x, cv2.COLOR_BGR2RGB); t = truth(ROOT / "data/public/labels/test" / (f.stem + ".txt"), img.shape[1], img.shape[0])
        total["onnx"] += count(decode(sess.run(None, {inp: (rgb.astype(np.float32) / 255).transpose(2, 0, 1)[None]})[0], *geo), t)
        total["rknn"] += count(decode(r.inference(inputs=[rgb[None]], data_format="nhwc")[0], *geo), t)
    r.release(); same = bool((total["onnx"] == total["rknn"]).all())
    print(f"\n공개 테스트 {len(files)}장, 입력 {H}x{W}")
    for k, label in (("onnx", "바꾸기 전 .onnx"), ("rknn", "바꾼 뒤 .rknn(시뮬레이터)")): print(f"  {label}: {total[k][0]}/{total[k][1]}개 찾음, 잘못된 인식 {total[k][2]}")
    print(f"NPU 한도 오류 {log.count('REGTASK')}개\n결론: " + ("변환 전후에 찾은 수와 잘못된 인식 수가 같음" if same else "변환 전후 결과가 다름")); sys.exit(0 if same else 2)
