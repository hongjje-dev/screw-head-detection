// draw.rs 가 부르는 OpenCV 함수.
// BGR 사진의 한 부분을 다른 크기로 바꾸기, 메모리에서 JPEG 으로 부호화하기, 메모리 풀기.

#include <opencv2/core.hpp>
#include <opencv2/imgproc.hpp>
#include <opencv2/imgcodecs.hpp>
#include <cstdlib>
#include <cstring>
#include <vector>

extern "C" {
int sb_misc_resize(const unsigned char* src, int w, int h, size_t step, int ow, int oh, int area, unsigned char* out) {
    if (!src || !out || w <= 0 || h <= 0 || ow <= 0 || oh <= 0 || step < (size_t)w * 3) return -1;
    try {
        cv::Mat s(h, w, CV_8UC3, (void*)src, step);
        cv::Mat o(oh, ow, CV_8UC3, out);
        cv::resize(s, o, cv::Size(ow, oh), 0, 0, area ? cv::INTER_AREA : cv::INTER_LINEAR);
        if (o.data != out) return -2;
        return 0;
    } catch (...) {
        return -3;
    }
}

int sb_misc_imencode_jpg(const unsigned char* bgr, int w, int h, int quality, unsigned char** out, size_t* len) {
    if (!bgr || !out || !len || w <= 0 || h <= 0) return -1;
    *out = nullptr;
    *len = 0;
    try {
        cv::Mat m(h, w, CV_8UC3, (void*)bgr);
        std::vector<unsigned char> buf;
        if (!cv::imencode(".jpg", m, buf, {cv::IMWRITE_JPEG_QUALITY, quality})) return -2;
        unsigned char* p = (unsigned char*)std::malloc(buf.size() ? buf.size() : 1);
        if (!p) return -4;
        if (!buf.empty()) std::memcpy(p, buf.data(), buf.size());
        *out = p;
        *len = buf.size();
        return 0;
    } catch (...) {
        return -3;
    }
}

void sb_misc_free(void* p) {
    std::free(p);
}
}
