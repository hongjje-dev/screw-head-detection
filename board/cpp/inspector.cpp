// inspector/pic.rs 가 부르는 OpenCV 함수. 실패는 음수 값으로 돌려준다.
// 영역 평균으로 크기 바꾸기, 메모리에서 JPEG 으로 부호화하기, 메모리 풀기.

#include <opencv2/core.hpp>
#include <opencv2/imgproc.hpp>
#include <opencv2/imgcodecs.hpp>
#include <cstdlib>
#include <cstring>
#include <vector>

extern "C" {
int sb_inspector_resize_area(const unsigned char* src, int w, int h, int ow, int oh, unsigned char* out) {
    if (!src || !out || w <= 0 || h <= 0 || ow <= 0 || oh <= 0) return -1;
    try {
        cv::Mat s(h, w, CV_8UC3, (void*)src);
        cv::Mat o(oh, ow, CV_8UC3, out);
        cv::resize(s, o, cv::Size(ow, oh), 0, 0, cv::INTER_AREA);
        if (o.data != out) return -2;
        return 0;
    } catch (...) {
        return -3;
    }
}

int sb_inspector_imencode_jpg(const unsigned char* bgr, int w, int h, int quality, unsigned char** out, size_t* len) {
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

void sb_inspector_free(void* p) {
    std::free(p);
}
}
