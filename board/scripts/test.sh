#!/bin/bash
# 시험. 릴리스로 컴파일하고 메모리를 지켜본다 (build.sh 와 같다).
# 쓰는 법: ./scripts/test.sh [cargo test 인자...]    예) ./scripts/test.sh angle
. "$(dirname "$0")/guard.sh"
guard cargo test --release -j"${JOBS:-2}" "$@"
