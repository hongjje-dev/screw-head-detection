#!/bin/bash
# 릴리스 빌드. 남은 메모리가 LOW_MB(기본 400) MB 아래로 내려가면 이 스크립트가 띄운 cargo 만 멈춘다.
# 쓰는 법: ./scripts/build.sh [cargo build 인자...]    JOBS=1 로 두면 한 번에 하나씩 컴파일한다
. "$(dirname "$0")/guard.sh"
guard cargo build --release -j"${JOBS:-2}" "$@"
