// angle.rs 가 부르는 OpenCV 함수.
// 영역 평균으로 줄이기, 열기 연산, 8방향 덩어리와 넓이, HSV 변환.

#include <opencv2/core.hpp>
#include <opencv2/imgproc.hpp>
#include <cstring>

extern "C" {
int sb_angle_resize_area(const unsigned char* src, int w, int h, size_t step, int ow, int oh, unsigned char* out) {
    if (!src || !out || w <= 0 || h <= 0 || ow <= 0 || oh <= 0 || step < (size_t)w * 3) return -1;
    try {
        cv::Mat s(h, w, CV_8UC3, (void*)src, step);
        cv::Mat o(oh, ow, CV_8UC3, out);
        cv::resize(s, o, cv::Size(ow, oh), 0, 0, cv::INTER_AREA);
        if (o.data != out) return -2;
        return 0;
    } catch (...) {
        return -3;
    }
}

int sb_angle_open(const unsigned char* src, int w, int h, int shape, int kw, int kh, unsigned char* out) {
    if (!src || !out || w <= 0 || h <= 0 || kw <= 0 || kh <= 0) return -1;
    try {
        cv::Mat s(h, w, CV_8UC1, (void*)src);
        cv::Mat o(h, w, CV_8UC1, out);
        cv::Mat k = shape == 1 ? cv::getStructuringElement(cv::MORPH_ELLIPSE, cv::Size(kw, kh)) : cv::Mat::ones(kh, kw, CV_8U);
        cv::morphologyEx(s, o, cv::MORPH_OPEN, k);
        if (o.data != out) return -2;
        return 0;
    } catch (...) {
        return -3;
    }
}

int sb_angle_components(const unsigned char* mask, int w, int h, int* labels, int* areas, int cap) {
    if (!mask || !labels || !areas || w <= 0 || h <= 0) return -1;
    try {
        cv::Mat m(h, w, CV_8UC1, (void*)mask);
        cv::Mat lab, stats, cent;
        int n = cv::connectedComponentsWithStats(m, lab, stats, cent, 8, CV_32S);
        if (n > cap) return -4;
        if (lab.type() != CV_32S || lab.rows != h || lab.cols != w) return -2;
        for (int y = 0; y < h; y++) std::memcpy(labels + (size_t)y * w, lab.ptr<int>(y), sizeof(int) * w);
        for (int i = 0; i < n; i++) areas[i] = stats.at<int>(i, cv::CC_STAT_AREA);
        return n;
    } catch (...) {
        return -3;
    }
}

int sb_angle_cv_hsv(const unsigned char* src, int w, int h, unsigned char* out) {
    if (!src || !out || w <= 0 || h <= 0) return -1;
    try {
        cv::Mat s(h, w, CV_8UC3, (void*)src);
        cv::Mat o(h, w, CV_8UC3, out);
        cv::cvtColor(s, o, cv::COLOR_BGR2HSV);
        if (o.data != out) return -2;
        return 0;
    } catch (...) {
        return -3;
    }
}
}
