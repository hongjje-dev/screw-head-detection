# screw-rs

**English summary.** A research example of screw recognition on an edge board (Rockchip RK3568), written in Rust (egui) and C++ (OpenCV, optional Basler pylon).
It finds screws in a camera picture with a one-class YOLO-type model on the NPU, reads how far each screw head has turned from a straight pen stroke drawn across the head and the body,
matches the screws to registered places on the part, and shows the result in a full-screen window.
The window also has screens for registering a part, browsing records, checking a new camera setup step by step, and waiting for a lost camera.
You can open the example screens without a camera, an NPU or a model, for example `screw-rs app --fake tests/data/gui_a/scenes/result`; the commands for the other screens are listed below.
You need to build it first (OpenCV required; built on aarch64 Debian 11 and on x86_64 Ubuntu 24.04).
On the result screen, blue rings are the screws found, purple is the pen line on the body, yellow is the pen line on the head, and the number is how far the head has turned (+ is clockwise).
The example scenes are computer-drawn with made-up numbers, not measurements.
It is an implementation example, not a finished product and not a measuring instrument. No model, no photos and no vendor libraries are in this folder; trained example models and the conversion script are in the [parent folder](../README.md).
The code comments and the screen texts are Korean. Our own code is AGPL-3.0 with an extra permission for the camera and NPU libraries (see the end).

---

나사를 인식하는 방법을 엣지 보드에서 돌려 본 연구용 구현 예제입니다. 완성품이 아니며, 정확도나 속도를 보증하지 않습니다.

검사 결과 화면에서 파란 원이 찾은 나사, 보라 선이 몸 쪽 펜 선, 노란 선이 머리 쪽 펜 선입니다. 각도의 + 는 시계 방향, - 는 시계 반대 방향입니다.
프로그램은 각도를 보여 줄 뿐 합격과 불합격을 정하지 않습니다. "정상"과 "오류" 표시는 사람이 기록 화면에서 합니다.

## 동작

나사를 조인 뒤 머리와 몸에 걸쳐 펜으로 곧은 선을 하나 긋습니다. 나사가 풀려 머리가 돌면 머리 쪽 선과 몸 쪽 선이 어긋납니다. 프로그램은 그 어긋난 각도를 읽습니다.

1. **사진 찍기**: 스페이스를 누르면 카메라의 가장 새 화면 한 장을 쓴다. 정한 시간(`max_frame_age`)보다 오래된 화면이면 검사하지 않고 카메라 화면이 없다고 알린다.
2. **나사 찾기**: 사진을 비율 그대로 줄여 회색 여백을 붙이고 NPU 로 모델을 돌린다. 나온 상자에서 신뢰도 하한을 넘는 것을 고르고, 겹친 것을 지워 나사 원(중심, 반지름)으로 바꾼다.
3. **면과 나사 번호**: 등록해 둔 면마다의 나사 배치와 사진의 특징(SIFT, 가장자리 방향)을 비교해 어느 면이 어느 방향으로 놓였는지 정하고, 찾은 나사를 등록한 자리에 짝짓는다. 사진 찍기에서는 확신하지 못하면 기록하지 않고, 면을 고르게 하거나 다시 찍게 한다. 등록한 면 사진이 없거나 `auto_face` 를 끄면 면을 알아보지 않고 지금 차례의 면으로 기록한다. 등록한 자리에 나사가 없으면 "못 찾음"이다.
4. **선 읽기**: 나사마다 중심을 다시 맞추고, 머리와 몸의 펜 선 방향 차이를 구한다. 흰 펜은 중심, 반지름, 문턱을 조금씩 바꿔 아홉 번 읽고 가운데 값을 답으로 한다. 가장 먼 값과의 차이가 10도를 넘거나 선이 약하면 "각도 못 읽음"이다. 차이가 6 ~ 10도이거나 선이 굵으면 어림값으로 본다. **어림값도 숫자는 다른 각도와 똑같이 나오고**, 사진 위의 머리 선과 몸 선만 점선으로 그려진다. 기록에는 `est` 로 남는다. 설정에서 "선 인식"을 끄면 이 단계를 건너뛴다.
5. **결과**: 원, 선, 각도를 사진 위에 그리고 면마다 스코어(찾은 나사 신뢰도의 합을 등록한 자리 수로 나눈 값)를 낸다. 이때 기록이 저장된다. "확정"을 누르면 카메라 화면으로 돌아가 다음 면을 찍고, "취소"를 누르면 방금 기록을 지운다.

**실시간 방식(`mode` 가 `live`)은 다릅니다.** 면을 알아보지 않고 지금 차례의 면으로 봅니다. `auto_save` 가 켜져 있으면 신뢰도 0.5 이상인 나사들이 세 화면 동안 제자리에 있을 때 묻지 않고 저장합니다. 그래서 다른 면을 놓아도 지금 차례의 면으로 저장될 수 있습니다.

**카메라가 끊기면.** 화면을 받지 못하면 카메라를 닫고 2초마다 다시 엽니다. 카메라 화면을 보고 있었다면 창이 떠서 지금 단계와 지난 시간을 보여 주고, 화면이 돌아오면 저절로 닫힙니다.
소스가 `basler` 이고 카메라가 USB 에 보이는데 10초 넘게 화면이 없으면, 바깥 도구에게 USB 전원을 껐다 켜 달라는 요청 파일을 `/run/screw-camera/revive` 에 씁니다. 요청은 60초에 한 번, 한 시간에 6번까지이고, 넘으면 카메라 선을 뽑았다 다시 꽂으라고 알립니다. 다시 열기는 그동안에도 계속합니다.
그 파일을 보고 전원을 다루는 도구는 이 저장소에 없습니다. 없어도 다시 열기는 합니다. `SCREW_CAMERA_REVIVE=0` 이면 요청하지 않습니다.

## 화면

| 화면 | 하는 일 |
|---|---|
| 검사 | 카메라 화면과 찍은 결과. 등록한 자리에 나사가 없으면 회색으로 표시하고, 선을 읽지 못하면 "각도 못 읽음"이라고 적는다. 아래에 부품 정보, 보드 상태, 처리 시간이 나온다 |
| 기록 | 날짜마다의 결과와 사진. 사람이 정상, 오류, 미정을 표시하고 메모를 적고 지운다 |
| 부품 등록 | 면을 카메라 아래 놓으면 찾은 나사에 원이 붙고, "등록"을 누르면 그 사진과 자리를 그 면의 기준으로 저장한다 |
| 설정 | 나사 인식 기준, 자리 허용 범위, 선 인식, 펜 색, 사진 저장. 카메라 튜닝도 여기서 열고, `setup_check` 를 켜면 설치 점검 버튼도 생긴다 |
| 설치 점검 | 카메라 위치를 새로 잡을 때 다섯 단계(준비 확인, 부품 놓기, 조리개, 초점, 밝기 자동 튜닝)로 맞춘다. 부품을 어느 쪽으로 옮길지 알려 주고, 초점 링을 돌리는 동안 선명도를 막대로 보여 준다 |
| 카메라 끊김 | 다시 연결하는 단계와 지난 시간 |

이 밖에 카메라 튜닝 화면(노출, 게인, 색)과 모델 비교 화면이 있습니다.
예시 화면은 아래의 `--fake` 로 열어 볼 수 있습니다. 예시 장면은 컴퓨터로 그린 것이고 수는 만들어 낸 것입니다.

## 하드웨어 없이 되는 것

| 하고 싶은 것 | 카메라 | NPU, 런타임, 모델 | 명령 |
|---|---|---|---|
| 화면 보기 | 없어도 된다 | 없어도 된다 | `screw-rs app --fake <장면 폴더>` |
| 시험 돌리기 | 없어도 된다 (셋은 건너뛴다) | 없어도 된다 | `./scripts/test.sh` |
| 선 읽기만 돌리기 | 없어도 된다 | 없어도 된다 | `cargo run --release --example penline_run -- 목록.jsonl 결과.jsonl` |
| 카메라 받아 보기 | 있어야 한다 | 없어도 된다 | `screw-rs camera auto` |
| 사진에서 나사 찾기 | 없어도 된다 | 있어야 한다 | `screw-rs detect 모델.rknn 사진.jpg` |
| 사진 폴더로 검사하기 | 없어도 된다 | 있어야 한다 | `screw-rs app`, 설정의 `source` 에 폴더 |
| 카메라로 검사하기 | 있어야 한다 | 있어야 한다 | `screw-rs app` |

어느 것이든 먼저 빌드해야 하므로 OpenCV 는 있어야 하고, 화면을 띄우려면 X11 화면과 EGL 이 되는 그래픽 드라이버가 있어야 합니다.
`--fake` 에서는 화면이 뜨고 눌리지만 답은 장면 폴더에 적어 둔 것뿐입니다. 폴더에는 `state.json`(상태), `frame.jpg`(카메라 화면), `shapes.json`(결과의 원과 선), `replies/`(요청의 답), `bytes/`(작은 사진)가 있습니다. 화면마다 이렇게 띄웁니다.

```
app="target/release/screw-rs app --fake tests/data"
$app/gui_a/scenes/result                                   # 결과
$app/demo/missing                                          # 못 찾은 나사가 있는 결과
$app/demo/lost                                             # 카메라 끊김
SCREW_START=drawer        $app/gui_a/scenes/result         # 설정
SCREW_START=records       $app/demo/records                # 기록
SCREW_START=register_easy $app/demo/register               # 부품 등록 (3면 칸을 누른다)
SCREW_START=doctor        $app/demo/install_place          # 설치 점검 2단계
SCREW_START=doctor        $app/demo/install_focus          # 3단계에서 "4 에 맞췄습니다" 를 누르면 4단계
```

화면에는 끝내는 버튼이 없습니다. F11 을 누르면 제목 줄이 있는 보통 창이 되고, 거기서 닫습니다. 터미널에서 Ctrl+C 를 눌러도 끝납니다. `SCREW_W`, `SCREW_H` 로 크기를 정했으면 F11 은 듣지 않습니다.
초점 장면은 답이 하나로 정해져 있어 막대가 움직이지 않습니다.

`SCREW_SHOT=그림.jpg` 를 더하면 화면 한 장을 저장하고, `SCREW_SHOT_QUIT=1` 도 주면 저장한 뒤 끝납니다.

## 코드의 짜임

```
카메라 / 사진 폴더          camera, cpp/camera.cpp, cpp/pylon.cpp
   │  최신 화면 한 장
   ▼
나사 찾기 (NPU)             detect, cv, rknn, cpp/bridge.cpp
   │  나사 원과 신뢰도
   ├──► 면과 놓인 방향       face_match, face, cpp/face.cpp   ◄── 등록한 면 사진과 자리 (store/refs)
   ▼
자리 짝짓기 + 선 각도        inspect, penline (흰 펜), angle (색 펜, 흰 펜의 예전 방식)
   │  나사마다의 표시와 요약
   ├──► 기록 (JSON 줄, 사진)  store
   ▼
화면                        draw, gui
```

| 자리 | 하는 일 |
|---|---|
| `src/inspector` | 위의 흐름을 차례로 돌리고 화면에 줄 상태를 만든다. 나사 찾기와 면 찾기는 함께 돈다 |
| `src/settings.rs` | 설정 파일 |
| `src/tuning*.rs` | Basler 카메라의 노출, 게인, 색 값을 화면에서 바꾸고 자동으로 맞춘다 |
| `src/doctor*` | 카메라 높이, 밝기, 초점 같은 설치 상태를 단계마다 점검한다 |
| `src/compare*` | 모델 여러 개를 같은 사진으로 비교한다 |
| `src/sysmon.rs` | CPU, 메모리, 온도, NPU, 디스크 |
| `cpp/` | OpenCV 와 pylon 을 부르는 얇은 C 함수 |
| `examples/penline_run.rs` | 사진과 나사 원 목록을 받아 선 읽기만 돌리는 도구 |

계산은 입력만 보고 답하는 함수로 나누고, 카메라, NPU, 파일, 화면은 가장자리의 얇은 부분에 두었습니다. 그래서 대부분의 시험은 하드웨어 없이 돕니다.
보드에서 측정한 시간과 이렇게 만든 까닭은 [docs/board-notes.md](docs/board-notes.md) 에 있습니다.

## 필요한 것

| 종류 | 만들 때 쓴 것 |
|---|---|
| 보드 | RK3568 (aarch64, 코어 4개), Debian 11, X11 화면 |
| 카메라 | USB 카메라(V4L2), 또는 Basler USB3 카메라(pylon 이 있을 때). 사진 폴더와 영상 파일, rtsp/http 주소도 소스로 적을 수 있다 |
| 빌드 | Rust 1.95 이상(1.100.1 사용), g++, pkg-config, OpenCV 4.5.1 (`libopencv-dev`; 4.6 에서도 빌드됨) |
| 실행 | EGL 이 되는 그래픽 드라이버, `libxkbcommon`, Rockchip `librknnrt.so`, 한글 글꼴 `fonts-nanum` |
| 고를 수 있음 | Basler pylon Software Suite (26.11.2 사용) |

**나사 찾기는 RK3568 의 NPU 가 있어야 합니다.** CPU 로 대신 돌리는 기능은 없습니다. NPU 가 없는 리눅스에서는 저장된 장면으로 화면을 보는 것(`app --fake`)과 하드웨어가 필요 없는 시험만 할 수 있습니다. x86_64 PC(Ubuntu 24.04, OpenCV 4.6)에서 빌드하고 예시 화면을 띄워 확인했습니다. 시험은 GStreamer 플러그인이 없으면 하나가 실패하고, 넣으면 모두 통과했습니다([시험](#시험)). 맥과 윈도는 지원하지 않습니다.

## 빌드

```
sudo apt install build-essential pkg-config libopencv-dev libxkbcommon0 libxkbcommon-x11-0 fonts-nanum
./scripts/build.sh            # cargo build --release + 메모리 감시. 그냥 cargo build --release 도 된다
```

데스크톱이 없는 최소 설치에서는 화면을 띄울 때 `libx11-xcb1 libxcursor1 libxi6 libxrandr2 libegl1 libgl1-mesa-dri` 도 있어야 합니다.

- **pylon 없이**: `/opt/pylon/bin/pylon-config` 가 없으면 `build.rs` 가 경고를 내고 Basler 기능을 뺀 채로 빌드합니다. 소스 `basler` 는 열 수 없습니다.
- **pylon 과 함께**: <https://www.baslerweb.com> 에서 Linux aarch64 용 pylon 을 받아 `/opt/pylon` 에 설치한 뒤 빌드합니다. **설치돼 있으면 따로 고르지 않아도 언제나 연결됩니다.** pylon 에는 Basler 의 사용 계약이 따로 있습니다. 이 저장소에는 pylon 파일이 없습니다.
- pylon 을 나중에 설치했으면 `cpp/` 의 파일 하나를 `touch` 한 뒤 다시 빌드합니다.
- `vendor/` 의 eframe 과 glutin 은 한 곳씩 고친 것입니다([vendor/CHANGES.md](vendor/CHANGES.md)).

## NPU 런타임과 모델 넣기

**런타임.** <https://github.com/airockchip/rknn-toolkit2/tree/v2.0.0-beta0/rknpu2/runtime/Linux/librknn_api/aarch64> 에서 `librknnrt.so` 를 받아 `/usr/lib/librknnrt.so` 에 둡니다. 경로는 코드에 정해져 있습니다(`src/rknn.rs`). 구조체는 2.0.0b0 판에 맞췄고, 만들 때도 그 판으로 돌렸습니다. 다른 판에서 되는지는 보지 않았습니다.

**모델.** 이 폴더에는 모델이 없습니다. 위 폴더의 [`weights/`](../weights)에 있는 모델을 [`convert/`](../convert)로 바꾸면 `.rknn` 과 옆 `.json` 이 나옵니다. 만들 때 쓴 모델은 Ultralytics YOLO26n (AGPL-3.0) 을 나사 한 종류로 다시 학습하고 rknn-toolkit2 2.5.0 으로 바꾼 것입니다. 자기 모델은 다음에 맞추면 됩니다.

| 항목 | 조건 |
|---|---|
| 파일 | RK3568 용 `.rknn`. `.onnx` 는 목록에 나오지만 돌릴 수 없다 |
| 옆 파일 | 같은 이름의 `.json`. 꼭 있어야 하는 것은 `{"imgsz": [세로, 가로]}`, 예: `{"imgsz": [800, 608]}` |
| 입력 | 한 장, RGB, uint8, NHWC. 크기는 `imgsz`. 여백은 회색 114 |
| 출력 | 첫 출력이 float 로 5 x N: cx 줄, cy 줄, w 줄, h 줄, 신뢰도 줄 (모델 입력의 픽셀). 종류는 하나 |

두 파일을 설정의 `models_dir` 에 넣습니다. 설정의 `model` 을 비우면 그 폴더의 `.rknn` 가운데 첫 것을 씁니다. 차례는 옆 `.json` 의 `tier` 칸으로 정합니다: `기본` 이 먼저, 그다음 칸이 없는 것, 그다음 나머지(`비교` 등)이고, 같으면 이름 순서입니다.

## 실행

```
cp settings.example.json settings.json      # 경로와 소스를 자기 것으로 고친다
target/release/screw-rs app settings.json   # 검사 화면
target/release/screw-rs detect 모델.rknn 사진.jpg ...            # 찾은 나사를 사진마다 JSON 한 줄로
target/release/screw-rs camera auto 10 1920 1080 out.jpg         # 카메라만 10초 받아 보기
cargo run --release --example penline_run -- 목록.jsonl 결과.jsonl  # 한 줄에 {"frame": 사진, "x":, "y":, "r":}
```

Basler 카메라가 여러 대면 환경 변수 `SCREW_BASLER_SERIAL` 에 쓸 카메라의 일련번호를 줍니다. `aravis` 는 OpenCV 가 GStreamer 를 넣어 빌드돼 있고 aravis 플러그인이 있어야 열립니다.
프로그램을 돌리는 사용자는 카메라와 NPU 장치(`/dev/video*`, `/dev/dri/*`; 보통 `video`, `render` 그룹)를 열 수 있어야 하고, Basler 카메라는 USB 장치 권한도 필요합니다.
설정 파일이 없으면 기본값으로 만듭니다. 부품 목록, 등록한 자리와 면 사진은 설정 파일 옆에 `products.json`, `references.json`, `faces/` 로 저장됩니다.
창은 화면 전체를 덮습니다. F11 을 누르면 보통 창이 되고 다시 누르면 화면 전체로 돌아갑니다. `SCREW_W`, `SCREW_H` 환경 변수를 주면 그 크기로 뜹니다.
쓰는 차례는 이렇습니다: 부품 등록(면마다 사진을 찍어 나사 자리를 저장) → 사진 찍기(스페이스) → 결과 확인 → 다음 면.

### 설정

`settings.example.json` 에 모든 칸이 있습니다. 값은 만들어 낸 것입니다. 소스가 `basler` 가 아니면 `camera_tuning` 은 걸리지 않습니다.

| 칸 | 뜻 |
|---|---|
| `source` | `auto`(USB 카메라 자동), 카메라 번호, `basler[:초당 장수][@가로x세로]`, `basler:req`(요청할 때마다 한 장), `aravis[:초당 장수]`, 사진 폴더, 영상 파일, 주소 |
| `camera_width`, `camera_height` | 카메라에 요청할 크기. 0 이면 카메라 기본값 |
| `folder_interval` | 사진 폴더일 때 다음 사진까지의 초 |
| `max_frame_age` | 이보다 오래된 화면은 검사하지 않는다(초) |
| `model`, `models_dir` | 모델 파일 이름과 폴더 |
| `mode` | `capture`(누를 때 검사) 또는 `live`(계속 검사). `auto_save`: 실시간에서 자동 저장 |
| `conf`, `conf_auto`, `conf_spot` | 신뢰도 하한. 자동이면 등록한 자리 안에서는 `conf_spot` 까지 받는다 |
| `use_reference`, `tolerance`, `tolerance_auto` | 등록한 자리를 쓸지, 자리에서 얼마나 떨어져도 되는지(반지름의 배) |
| `auto_face`, `face_matcher`, `face_photos` | 면을 자동으로 고를지, 방법(`new` / `old`), 돌려 찍은 등록 사진도 쓸지(`turned` / `one`) |
| `recognize`, `pen`, `line_reader` | `line` / `screw`(나사만), 펜 색(흰색, 노랑, 초록, 분홍, 파랑, 주황, 빨강), 흰 선 읽기 방법(`new` / `old`) |
| `save_images`, `save_max_side`, `save_quality`, `records_dir`, `records_max_gb` | 사진 저장, 긴 변, JPEG 품질, 기록 폴더, 저장 한도 |
| `tuning_screen`, `register_screen` | 튜닝 화면(`new` / `old`), 등록 화면(`easy` 면 쉬운 화면) |
| `setup_check`, `setup_flow`, `size_guide` | 설치 점검(`on` / `reference`), 차례로 따라 하는 점검(`guided`), 부품마다 3면 등록 사진에서 몸통의 상자 [x0, y0, x1, y1] |
| `camera_tuning` | Basler 카메라에 걸 값. 튜닝 화면이 저장한다 |
| `jpeg_quality`, `stream_width` | 상태로 내보내는 카메라 그림의 품질과 폭 |
| `port`, `remote_control` | 읽고 그대로 저장하지만 지금 코드는 쓰지 않는다 |

소스에 적은 주소의 비밀번호는 `settings.json` 에 그대로 저장됩니다. 화면과 기록에서는 `이름:비밀번호@` 의 비밀번호와 `pwd=`, `token=` 같은 칸의 값만 `***` 로 바꿉니다. 다른 모양으로 적은 비밀 값은 그대로 보입니다.

프로그램은 켤 때 설정을 한 번 읽습니다. 파일을 손으로 고칠 때는 프로그램을 먼저 끝냅니다.

## 서비스로 설치

```
sudo mkdir -p /opt/screw-rs/models && sudo chown -R "$USER" /opt/screw-rs
cp target/release/screw-rs /opt/screw-rs/
cp settings.example.json /opt/screw-rs/settings.json        # 고친다
# install/screw-rs.service 의 UserName 을 바꾼 뒤
sudo cp install/screw-rs.service /etc/systemd/system/
sudo systemctl daemon-reload && sudo systemctl enable --now screw-rs
```

## 시험

```
./scripts/test.sh                 # 전부. cargo test --release 와 같다
./scripts/test.sh penline         # 이름에 penline 이 든 것만
```

- 메모리가 작은 보드에서는 시험을 컴파일할 때 스왑이 필요할 수 있습니다. `JOBS=1` 은 한 번에 하나씩 컴파일하고, `LOW_MB` 는 멈추는 기준(MB)입니다.
- 카메라가 있어야 하는 시험 셋은 건너뛰게 표시돼 있습니다.
- 임시 폴더(`/tmp`)의 디스크에 1 GB 넘게 남아 있어야 합니다. 모자라면 사진을 저장하지 않는 것이 정해진 동작이라 `recdir_host` 의 시험 셋이 실패합니다. 다른 곳은 `TMPDIR` 로 줍니다.
- `tests/sysmon_shell.rs` 의 코어 4개와 온도는 만들어 낸 파일에서 읽습니다. 실제 기계를 읽는 시험은 `/proc/stat`, `/proc/meminfo` (메모리 1000 MB 넘게) 와 디스크가 있어야 합니다.
- `src/camera.rs` 의 `bayer_capture_turns_gstreamer_rggb_into_right_colours` 는 GStreamer 의 `videotestsrc` 가 있어야 합니다. Ubuntu 24.04 에서는 `gstreamer1.0-plugins-base`, `-good`, `-bad` 를 넣고 통과했습니다.
- `src/camera.rs` 의 시험 하나는 pylon 이 `/opt/pylon` 에 있는지에 따라 답이 달라집니다.
- `tests/data` 의 사진과 장면은 만들어 낸 것입니다(프로그램으로 그린 부품과 원). `angle_numpy.json`, `inspect_pyfmt.json`, `inspect_pyrepr.json` 은 numpy 와 파이썬이 낸 수입니다.

## 알려진 한계

- 곧은 선 하나로 읽으므로 각도는 -90도에서 90도 사이로만 나옵니다. 머리가 반 바퀴나 한 바퀴 돌면 0도로 읽히고, 100도 돌면 -80도로 읽힙니다. 0도는 나사가 돌지 않았다는 증거가 아닙니다.
- 한 종류(나사)만 찾는 모델만 됩니다.
- Basler 카메라의 크기는 센서 하나에 맞춰 정해져 있습니다(기본 2048x1536, 최대 2064x1552). 다른 센서면 코드를 고쳐야 합니다.
- 소스가 `basler` 이고 예시 설정을 그대로 쓰면 노출 20 ms, 게인 0, 자동 조절 꺼짐이 카메라에 걸립니다.
- 화면은 X11 에서만 뜹니다. Wayland 기능은 빌드에 넣지 않았습니다.
- 카메라 높이가 등록할 때와 많이 다르면 면 맞추기가 되지 않습니다. 되는 배율은 나사가 셋 이상인 면에서 약 0.90 ~ 1.10, 둘뿐인 면에서 약 0.82 ~ 1.22 입니다.
- 나사가 둘뿐인 면은 배치만으로는 확신하지 않습니다. 등록한 면 사진이 있어야 합니다.
- 설치 점검은 3면을 기준으로 높이를 보도록 코드에 정해져 있습니다. NPU 사용률의 경로도 RK3568 의 것입니다.
- 화면 글은 한국어뿐입니다.

## 들어 있지 않은 것

| 없는 것 | 까닭 |
|---|---|
| 보드용 모델(`.rknn`) | 넣지 않았다. 학습 코드와 `.pt` 모델, 변환 코드는 [위 폴더](../README.md)에 있다 |
| 사진, 검사 기록, 등록한 부품의 자료 | 넣지 않았다. 시험 자료는 만들어 낸 것이다 |
| 위의 것이 있어야 도는 시험 | 넣지 않았다 |
| 멈춘 카메라의 USB 전원을 껐다 켜는 도구 | 보드의 전원 배선에 따라 다르다 |
| Basler pylon, Rockchip `librknnrt.so` 와 그 헤더 | 각 회사의 계약에 따라 직접 받아야 한다 |

`PART-01` 같은 이름과 코드 안의 자리 숫자는 예로 든 것입니다.

## 라이선스

Copyright (C) 2026 hongjje-dev

이 폴더의 우리 코드는 **AGPL-3.0** (버전 3만, `AGPL-3.0-only`) 을 따릅니다. 전문은 [`../LICENSE`](../LICENSE) 에 있습니다. `vendor/` 는 원래의 라이선스(Apache-2.0)를 따릅니다.

**추가 허가 (AGPL-3.0 제7조).** 이 폴더의 우리 코드를 Basler pylon 또는 Rockchip RKNN 런타임(`librknnrt`)과 연결하거나 합쳐서 쓰고 나눠 주는 것을 허락합니다. 그때 그 라이브러리의 소스까지 AGPL-3.0 으로 내놓을 필요는 없습니다. 나머지 부분에는 AGPL-3.0 이 그대로 적용되고, 각 라이브러리의 조건은 따로 지켜야 합니다. 이 허가는 고친 판에서 뺄 수 있습니다. 이 허가는 이 폴더에서 저작권자 hongjje-dev 가 직접 쓴 코드에만 적용됩니다. 다른 사람의 코드, Ultralytics 의 코드, 그것으로 학습한 모델에는 적용되지 않습니다.

> Additional permission under GNU AGPL version 3 section 7: if you modify our code in this folder, or any covered work based on it, by linking or combining it with Basler pylon or the Rockchip RKNN runtime (or modified versions of those libraries), the licensors of our code grant you additional permission to convey the resulting work. This permission covers only the code in this folder written by hongjje-dev. It does not cover third-party code, Ultralytics code, or models trained with it.

이 프로젝트는 Basler, Rockchip 과 관계가 없습니다. 함께 들어 있거나 필요한 다른 사람의 소프트웨어는 [THIRD_PARTY.md](THIRD_PARTY.md) 에 적었습니다. pylon 과 librknnrt 는 소스가 공개되지 않은 라이브러리이고 각자의 조건이 있습니다.
