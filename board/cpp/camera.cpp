// camera.rs 가 부르는 OpenCV 함수.
// 사진 파일을 풀어 EXIF 방향대로 돌리기, 영상 장치나 주소를 열고 설정하고 읽기,
// Bayer 화소를 BGR 로 바꾸기.
// 주소에 @ 나 = 가 있으면 여는 동안 OpenCV 와 FFmpeg 의 기록을 끈다. 열지 못하면 비밀번호가 든 주소를 그대로 적을 때가 있기 때문이다.
// FFmpeg 의 기록은 libavutil 이 공유 라이브러리로 연결돼 있을 때만 끌 수 있다.

#include <opencv2/core.hpp>
#include <opencv2/core/utils/logger.hpp>
#include <opencv2/imgproc.hpp>
#include <opencv2/imgcodecs.hpp>
#include <opencv2/videoio.hpp>
#include <cstring>
#include <cstddef>
#include <climits>
#include <cstdarg>
#include <string>
#include <dlfcn.h>

namespace {
cv::Mat* to_bgr(const cv::Mat& m) {
    if (m.empty() || m.depth() != CV_8U) return nullptr;
    cv::Mat* out = new cv::Mat();
    if (m.channels() == 3) *out = m;
    else if (m.channels() == 1) cv::cvtColor(m, *out, cv::COLOR_GRAY2BGR);
    else if (m.channels() == 4) cv::cvtColor(m, *out, cv::COLOR_BGRA2BGR);
    else { delete out; return nullptr; }
    return out;
}

const int TILE = 128;
cv::Mat lay_turned(const cv::Mat& src, int o) {
    const int H = src.rows, W = src.cols;
    const bool row_back = o == 6 || o == 7;
    const bool col_back = o == 7 || o == 8;
    cv::Mat dst(W, H, CV_8UC3);
    const ptrdiff_t go = col_back ? -(ptrdiff_t)dst.step : (ptrdiff_t)dst.step;
    for (int by = 0; by < H; by += TILE) {
        const int ey = by + TILE < H ? by + TILE : H;
        for (int bx = 0; bx < W; bx += TILE) {
            const int ex = bx + TILE < W ? bx + TILE : W;
            for (int sy = by; sy < ey; sy++) {
                const int dx = row_back ? H - 1 - sy : sy;
                const unsigned char* s = src.ptr(sy) + (size_t)bx * 3;
                unsigned char* d = dst.ptr(col_back ? W - 1 - bx : bx) + (size_t)dx * 3;
                for (int sx = bx; sx < ex; sx++, s += 3, d += go) { d[0] = s[0]; d[1] = s[1]; d[2] = s[2]; }
            }
        }
    }
    return dst;
}

void turn(cv::Mat& m, int o) {
    if (o >= 5 && o <= 8 && m.type() == CV_8UC3 && !m.empty()) {
        m = lay_turned(m, o);
        return;
    }
    switch (o) {
        case 2: cv::flip(m, m, 1); break;
        case 3: cv::flip(m, m, -1); break;
        case 4: cv::flip(m, m, 0); break;
        case 5: cv::transpose(m, m); break;
        case 6: cv::transpose(m, m); cv::flip(m, m, 1); break;
        case 7: cv::transpose(m, m); cv::flip(m, m, -1); break;
        case 8: cv::transpose(m, m); cv::flip(m, m, 0); break;
        default: break;
    }
}

bool may_hold_a_secret(const std::string& address) {
    return address.find_first_of("@=") != std::string::npos;
}

typedef void (*AvLog)(void*, int, const char*, va_list);
typedef void (*AvSetLog)(AvLog);

void av_silent(void*, int, const char*, va_list) {}

struct QuietLog {
    const bool on;
    const cv::utils::logging::LogLevel old;
    AvSetLog av_set;
    AvLog av_usual;
    explicit QuietLog(bool hide) : on(hide), old(cv::utils::logging::getLogLevel()), av_set(nullptr), av_usual(nullptr) {
        if (!on) return;
        cv::utils::logging::setLogLevel(cv::utils::logging::LOG_LEVEL_SILENT);
        av_set = reinterpret_cast<AvSetLog>(dlsym(RTLD_DEFAULT, "av_log_set_callback"));
        av_usual = reinterpret_cast<AvLog>(dlsym(RTLD_DEFAULT, "av_log_default_callback"));
        if (av_set && av_usual) av_set(av_silent);
    }
    ~QuietLog() {
        if (!on) return;
        if (av_set && av_usual) av_set(av_usual);
        cv::utils::logging::setLogLevel(old);
    }
    QuietLog(const QuietLog&) = delete;
    QuietLog& operator=(const QuietLog&) = delete;
};
}

extern "C" {
void* sb_camera_imdecode(const unsigned char* data, size_t n, int turn_to, int* w, int* h) {
    if (!data || n == 0 || n > (size_t)INT_MAX) return nullptr;
    try {
        const cv::Mat buf(1, (int)n, CV_8U, const_cast<unsigned char*>(data));
        cv::Mat img = cv::imdecode(buf, cv::IMREAD_COLOR | cv::IMREAD_IGNORE_ORIENTATION);
        if (img.empty()) return nullptr;
        turn(img, turn_to);
        cv::Mat* m = to_bgr(img);
        if (!m) return nullptr;
        *w = m->cols; *h = m->rows;
        return m;
    } catch (...) {
        return nullptr;
    }
}

int sb_camera_take(void* mat, unsigned char* dst, size_t n) {
    cv::Mat* m = static_cast<cv::Mat*>(mat);
    if (!m) return -1;
    int r = -2;
    size_t row = (size_t)m->cols * 3;
    if (row * (size_t)m->rows == n) {
        for (int y = 0; y < m->rows; y++) std::memcpy(dst + row * y, m->ptr(y), row);
        r = 0;
    }
    delete m;
    return r;
}

void sb_camera_drop(void* mat) { delete static_cast<cv::Mat*>(mat); }

void* sb_camera_open(int index, const char* url) {
    try {
        const std::string address(url ? url : "");
        const QuietLog quiet(index < 0 && may_hold_a_secret(address));
        cv::VideoCapture* c = index >= 0 ? new cv::VideoCapture(index, cv::CAP_V4L2) : new cv::VideoCapture(address);
        if (index >= 0 && !c->isOpened()) { delete c; c = new cv::VideoCapture(index); }
        if (!c->isOpened()) { delete c; return nullptr; }
        return c;
    } catch (...) {
        return nullptr;
    }
}

int sb_camera_setup(void* cap, int buffer_size, int width, int height) {
    cv::VideoCapture* c = static_cast<cv::VideoCapture*>(cap);
    if (!c) return -1;
    try {
        if (buffer_size > 0) c->set(cv::CAP_PROP_BUFFERSIZE, buffer_size);
        if (width > 0 && height > 0) {
            c->set(cv::CAP_PROP_FOURCC, cv::VideoWriter::fourcc('M', 'J', 'P', 'G'));
            c->set(cv::CAP_PROP_FRAME_WIDTH, width);
            c->set(cv::CAP_PROP_FRAME_HEIGHT, height);
        }
        return 0;
    } catch (...) {
        return -2;
    }
}

double sb_camera_fps(void* cap) {
    cv::VideoCapture* c = static_cast<cv::VideoCapture*>(cap);
    if (!c) return 0.0;
    try {
        return c->get(cv::CAP_PROP_FPS);
    } catch (...) {
        return 0.0;
    }
}

void* sb_camera_read(void* cap, int* w, int* h) {
    cv::VideoCapture* c = static_cast<cv::VideoCapture*>(cap);
    if (!c) return nullptr;
    try {
        cv::Mat frame;
        if (!c->read(frame)) return nullptr;
        cv::Mat* m = to_bgr(frame);
        if (!m) return nullptr;
        *w = m->cols; *h = m->rows;
        return m;
    } catch (...) {
        return nullptr;
    }
}

void* sb_camera_open_gst(const char* pipeline) {
    try {
        cv::VideoCapture* c = new cv::VideoCapture(std::string(pipeline ? pipeline : ""), cv::CAP_GSTREAMER);
        if (!c->isOpened()) { delete c; return nullptr; }
        return c;
    } catch (...) {
        return nullptr;
    }
}

void* sb_camera_read_bayer(void* cap, int* w, int* h) {
    cv::VideoCapture* c = static_cast<cv::VideoCapture*>(cap);
    if (!c) return nullptr;
    try {
        cv::Mat frame;
        if (!c->read(frame) || frame.empty() || frame.channels() != 1 || frame.depth() != CV_8U) return nullptr;
        cv::Mat* m = new cv::Mat();
        cv::cvtColor(frame, *m, cv::COLOR_BayerBG2BGR);
        *w = m->cols; *h = m->rows;
        return m;
    } catch (...) {
        return nullptr;
    }
}

void sb_camera_release(void* cap) {
    cv::VideoCapture* c = static_cast<cv::VideoCapture*>(cap);
    if (!c) return;
    try { c->release(); } catch (...) {}
    delete c;
}
}
