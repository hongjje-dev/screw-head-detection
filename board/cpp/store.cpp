// store/image.rs 가 부르는 OpenCV 함수.
// 저장할 사진을 줄여 JPEG 으로 부호화하고(sb_store_encode), 쓴 메모리를 푼다.

#include <opencv2/core.hpp>
#include <opencv2/imgproc.hpp>
#include <opencv2/imgcodecs.hpp>
#include <cstdlib>
#include <cstring>
#include <vector>

extern "C" {
int sb_store_encode(const unsigned char* bgr, int w, int h, int ow, int oh, int quality, unsigned char** out, size_t* out_len) {
    if (!bgr || !out || !out_len || w <= 0 || h <= 0 || ow <= 0 || oh <= 0) return -1;
    *out = nullptr;
    *out_len = 0;
    try {
        cv::Mat src(h, w, CV_8UC3, (void*)bgr);
        cv::Mat small;
        if (ow != w || oh != h) {
            cv::resize(src, small, cv::Size(ow, oh), 0, 0, cv::INTER_AREA);
        } else {
            small = src;
        }
        std::vector<unsigned char> buf;
        std::vector<int> params = {cv::IMWRITE_JPEG_QUALITY, quality};
        if (!cv::imencode(".jpg", small, buf, params)) return -2;
        unsigned char* p = (unsigned char*)std::malloc(buf.size() ? buf.size() : 1);
        if (!p) return -3;
        if (!buf.empty()) std::memcpy(p, buf.data(), buf.size());
        *out = p;
        *out_len = buf.size();
        return 0;
    } catch (...) {
        return -4;
    }
}

void sb_store_free(void* p) { std::free(p); }
}
