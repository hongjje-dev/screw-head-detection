# 출처와 라이선스

Copyright (C) 2026 hongjje-dev

이 저장소의 코드와 모델은 **GNU AGPL-3.0**(버전 3만, `AGPL-3.0-only`)을 따른다. 전문은 [`LICENSE`](LICENSE). 예외는 `board/vendor/`(eframe, glutin의 고친 판, Apache-2.0)이다. `board/`가 쓰는 다른 소프트웨어는 [`board/THIRD_PARTY.md`](board/THIRD_PARTY.md)에 적었다. `board/`의 우리 코드에는 카메라·NPU 라이브러리와 함께 쓸 수 있다는 [추가 허가](board/README.md#라이선스)가 있다. `board/src/rknn.rs`가 Rockchip 인터페이스를 따라 적은 부분의 출처는 `board/THIRD_PARTY.md` 2절에 있다.

## Ultralytics
- 학습·추론에 [Ultralytics](https://github.com/ultralytics/ultralytics) 8.4.174를 쓴다. AGPL-3.0, © Ultralytics. 코드는 들어 있지 않고 설치할 때 받는다
- `weights/yolo26n.pt`: Ultralytics가 배포한 COCO 학습 모델을 **바꾸지 않고** 넣은 것. AGPL-3.0. [공식 v8.4.0 배포 파일](https://github.com/ultralytics/assets/releases/tag/v8.4.0)과 같다(SHA-256 `9b09cc8bf347f0fc8a5f7657480587f25db09b34bf33b0652110fb03a8ad4fef`). 파일 안의 `/home/lq` 경로, git 정보, 날짜는 이 배포 파일에 원래 있던 것이다
- `weights/stage1.pt`, `stage2.pt`, `stage3.pt`: 위 모델에서 출발해 2026년 10월에 나사 사진으로 더 학습한 **수정본**. AGPL-3.0. 파일에 남은 컴퓨터 경로와 날짜를 지웠고 가중치 값은 그대로다
- 이 저장소는 Ultralytics와 관계가 없고, Ultralytics가 보증하지 않는다

## 공개 학습 데이터
학습 사진은 이 저장소에 없다. `prepare_data.py`가 원래 배포처에서 받는다. 예외로 `docs/examples.jpg`에 아래 screwdetectclassification의 테스트 사진 3장(`23_02_06_320`, `331`, `342`)이 들어 있다. 크기를 줄이고 인식 결과를 그려 넣었으며, 원본의 MIT 라이선스([`licenses/MIT.txt`](licenses/MIT.txt))를 따른다.

| 자료 | 만든 곳 | 라이선스 | 쓴 부분 | 바꾼 점 |
|---|---|---|---|---|
| [screwdetectclassification](https://universe.roboflow.com/rf100-vl/screwdetectclassification-xrrbi-hkwlh-lybq) (Roboflow 100-VL) | 이름이 공개되지 않은 Roboflow 사용자. RF100-VL로 묶은 곳은 Roboflow와 Carnegie Mellon University(Robicheaux 외, [arXiv 2505.20612](https://arxiv.org/abs/2505.20612)). 받는 곳은 [LibreYOLO 재배포본](https://huggingface.co/datasets/LibreYOLO/rf100-vl)이고, 임시본이라 내려갈 수 있다 | 데이터셋 표기 MIT, RF100-VL README Apache-2.0 | 370장 전부 | 나사 5종을 1종으로, 학습·검증·테스트를 다시 나눔 |
| [NPU-BOLT](https://www.kaggle.com/datasets/yartinz/npu-bolt) ([arXiv 2205.11191](https://arxiv.org/abs/2205.11191)) | Yadian Zhao, Zhenglin Yang, Chao Xu | CC0 1.0 | 저자가 만든 사진 204장과 3D 그림 17장 | 볼트 머리·너트·흐린 볼트를 1종으로, 옆모습 볼트 49개는 라벨만 뺌, 긴 변 1280으로 줄임. 저자가 인터넷에서 모은 사진은 뺌 |

라이선스 전문: [`licenses/`](licenses/). 데이터셋에 저작권자 이름이 적혀 있지 않아 `MIT.txt`는 표준 문구 그대로다.

## 추가 사진
3단계 모델은 추가 사진 6장도 학습했다. 사진과 라벨은 이 저장소에 들어 있지 않다.

## 변환 도구
`convert/`는 Rockchip의 rknn-toolkit2 2.5.0을 PyPI에서 받아 쓴다. 이 도구는 오픈소스가 아니라 Rockchip의 [RKNN SDK 조건](https://github.com/airockchip/rknn-toolkit2/blob/master/LICENSE)을 따른다. Rockchip 제품용 개발과 시험에만 쓸 수 있고, 설치하면 동의한 것으로 본다. 도구와 실행 파일은 이 저장소에 없다. 만든 Docker 이미지에는 이 도구가 들어 있으니 이미지를 남에게 주기 전에 조건을 확인한다.
