// cv.rs 가 부르는 OpenCV 함수.
// 사진 읽기와 쓰기, letterbox(회색 여백, BGR -> RGB), 겹친 상자 지우기(NMS).
// 실패와 예외는 음수 값으로 돌려준다. 아주 긴 사진도 letterbox 에서 한 변이 1 픽셀보다 작아지지 않는다.

#include <opencv2/core.hpp>
#include <opencv2/imgproc.hpp>
#include <opencv2/imgcodecs.hpp>
#include <opencv2/dnn.hpp>
#include <algorithm>
#include <cmath>
#include <cstring>
#include <cstdlib>
#include <vector>

extern "C" {
int sb_imread(const char* path, unsigned char** out, int* w, int* h) {
    if (!path || !out || !w || !h) return -1;
    *out = nullptr;
    *w = 0; *h = 0;
    try {
        cv::Mat m = cv::imread(path, cv::IMREAD_COLOR);
        if (m.empty() || m.type() != CV_8UC3) return -2;
        if (!m.isContinuous()) m = m.clone();
        const size_t n = m.total() * 3;
        unsigned char* p = (unsigned char*)std::malloc(n);
        if (!p) return -4;
        std::memcpy(p, m.data, n);
        *out = p;
        *w = m.cols; *h = m.rows;
        return 0;
    } catch (...) {
        return -3;
    }
}

void sb_free(void* p) { std::free(p); }

int sb_imwrite(const char* path, const unsigned char* bgr, int w, int h, int quality) {
    if (!path || !bgr || w <= 0 || h <= 0) return -1;
    try {
        cv::Mat m(h, w, CV_8UC3, (void*)bgr);
        std::vector<int> p = {cv::IMWRITE_JPEG_QUALITY, quality};
        return cv::imwrite(path, m, p) ? 0 : -2;
    } catch (...) {
        return -3;
    }
}

int sb_letterbox(const unsigned char* bgr, int w, int h, int ow, int oh, unsigned char* out_rgb, double* scale, int* left, int* top) {
    if (!bgr || !out_rgb || !scale || !left || !top || w <= 0 || h <= 0 || ow <= 0 || oh <= 0) return -1;
    try {
        cv::Mat src(h, w, CV_8UC3, (void*)bgr);
        double s = std::min((double)oh / h, (double)ow / w);
        int nh = std::max(1, std::min(oh, (int)std::lround(h * s))), nw = std::max(1, std::min(ow, (int)std::lround(w * s)));
        cv::Mat out(oh, ow, CV_8UC3, cv::Scalar(114, 114, 114));
        int t = (oh - nh) / 2, l = (ow - nw) / 2;
        cv::Mat r;
        cv::resize(src, r, cv::Size(nw, nh), 0, 0, cv::INTER_LINEAR);
        r.copyTo(out(cv::Rect(l, t, nw, nh)));
        cv::Mat rgb(oh, ow, CV_8UC3, out_rgb);
        cv::cvtColor(out, rgb, cv::COLOR_BGR2RGB);
        if (rgb.data != out_rgb) return -2;
        *scale = s; *left = l; *top = t;
        return 0;
    } catch (...) {
        return -3;
    }
}

int sb_nms(const float* boxes, const float* scores, int n, float score_th, float nms_th, int* keep, int keep_cap) {
    if (n < 0 || keep_cap < 0 || !boxes || !scores || !keep) return -1;
    if (n == 0) return 0;
    try {
        std::vector<cv::Rect2d> b; std::vector<float> sc;
        b.reserve(n); sc.reserve(n);
        for (int i = 0; i < n; i++) { b.emplace_back(boxes[4 * i], boxes[4 * i + 1], boxes[4 * i + 2], boxes[4 * i + 3]); sc.push_back(scores[i]); }
        std::vector<int> idx;
        cv::dnn::NMSBoxes(b, sc, score_th, nms_th, idx);
        int k = 0;
        for (int i : idx) {
            if (k >= keep_cap) break;
            if (i < 0 || i >= n) return -2;
            keep[k++] = i;
        }
        return k;
    } catch (...) {
        return -3;
    }
}
}
