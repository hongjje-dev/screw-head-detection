"""Ultralytics .pt 파일에서 학습한 컴퓨터의 경로, git 정보, 날짜를 지운다. 가중치 값은 바꾸지 않고, 저장한 뒤 원본과 같은지 확인한다.
  python clean_weights.py 원본.pt 새파일.pt

Ultralytics는 .pt에 데이터·출발 모델·저장 폴더의 전체 경로와 git 정보, 저장한 날짜와 시간대를 남기고, .onnx로 내보낼 때 데이터 경로를 설명란에 쓴다.
모델을 남에게 주기 전에 한 번 돌리면 된다. 학습이 끝난 파일(best.pt)에만 쓴다.
.pt는 여는 것만으로 안에 든 코드가 실행될 수 있다. 직접 만들었거나 믿는 파일만 연다.
"""
import re, sys
from pathlib import Path
import torch

PATH_KEYS = ("model", "data", "project", "name", "save_dir", "resume", "cfg", "pretrained", "source", "distill_model")   # 학습 설정 중 경로나 폴더 이름이 들어가는 칸


HOME = re.compile(r"/Users/|/home/|/private/|/tmp/|[A-Za-z]:\\\\")                                       # 이런 말이 남으면 실패로 본다


def load(p):
    return torch.load(p, map_location="cpu", weights_only=False)                 # .pt에 모델 객체가 들어 있어 weights_only로는 열리지 않는다


def clean(src, dst):
    if Path(src).resolve() == Path(dst).resolve(): sys.exit("원본에 덮어쓰지 않습니다. 새 파일 이름을 주세요")
    ck = load(src); m = ck.get("model")
    if m is None: sys.exit(f"학습이 끝나지 않은 파일입니다: {src}. best.pt를 쓰세요")
    for args in (ck.get("train_args"), getattr(m, "args", None)):
        if isinstance(args, dict):
            for k in PATH_KEYS: args.pop(k, None)
    for k in ("git", "date"): ck.pop(k, None)
    if getattr(m, "pt_path", None): m.pt_path = ""
    if isinstance(getattr(m, "yaml", None), dict) and m.yaml.get("yaml_file"): m.yaml["yaml_file"] = Path(str(m.yaml["yaml_file"])).name
    left = {k: v for k, v in ck.items() if k not in ("model", "train_results")}, getattr(m, "args", None), getattr(m, "yaml", None)
    if HOME.search(str(left)): sys.exit("지우지 못한 경로가 남아 저장하지 않았습니다. PATH_KEYS에 칸 이름을 더하세요")
    torch.save(ck, dst)


def same_values(a, b):
    """두 .pt의 가중치가 이름, 자료형, 값까지 모두 같은가."""
    x, y = (load(p)["model"].state_dict() for p in (a, b))
    return list(x) == list(y) and all(x[k].dtype == y[k].dtype and torch.equal(x[k], y[k]) for k in x), len(x)


if __name__ == "__main__":
    if len(sys.argv) != 3: sys.exit(__doc__)
    src, dst = map(Path, sys.argv[1:])
    clean(src, dst); ok, n = same_values(src, dst)
    print(f"{dst}: 가중치 {n}개 " + ("모두 원본과 같음" if ok else "가 원본과 다름")); sys.exit(0 if ok else 1)
