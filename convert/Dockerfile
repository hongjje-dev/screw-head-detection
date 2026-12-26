# .pt → .rknn 변환 환경. rknn-toolkit2가 리눅스에서만 돌아 컨테이너로 만든다. 도구는 빌드할 때 PyPI에서 받는다
FROM --platform=linux/amd64 python:3.11-slim-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends libgl1 libglib2.0-0 && rm -rf /var/lib/apt/lists/*
COPY requirements.txt /tmp/requirements.txt
RUN pip install --no-cache-dir -r /tmp/requirements.txt --extra-index-url https://download.pytorch.org/whl/cpu
ENV YOLO_CONFIG_DIR=/tmp/yolo YOLO_AUTOINSTALL=false HOME=/tmp PYTHONDONTWRITEBYTECODE=1
WORKDIR /repo/convert
ENTRYPOINT ["python", "convert.py"]
