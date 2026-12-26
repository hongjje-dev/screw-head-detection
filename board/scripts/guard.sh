# build.sh 와 test.sh 가 읽어 들인다. guard <명령...>: 명령을 새 프로세스 묶음으로 띄우고 메모리가 모자라면 그 묶음만 멈춘다.
cd "$(dirname "${BASH_SOURCE[0]}")/.." || exit 1

guard() {
  local pid free
  setsid "$@" &
  pid=$!
  trap 'kill -- -$pid 2>/dev/null' INT TERM
  while kill -0 "$pid" 2>/dev/null; do
    free=$(awk '/MemAvailable/{print int($2/1024)}' /proc/meminfo)
    if [ "$free" -lt "${LOW_MB:-400}" ]; then
      echo "남은 메모리 ${free} MB: cargo 를 멈춥니다" >&2
      kill -- -"$pid" 2>/dev/null
    fi
    sleep 2
  done
  wait "$pid"
}
