// face.rs 가 부르는 OpenCV 함수. 예외는 음수 값으로 돌려준다.
// 회색 변환, 파일 풀기, 줄이기, CLAHE, SIFT, 흐림과 Sobel, 아핀 변형,
// FLANN 색인과 근접 짝, 호모그래피, 부분 아핀, 좌표 변환, 넓이.

#include <opencv2/core.hpp>
#include <opencv2/imgproc.hpp>
#include <opencv2/imgcodecs.hpp>
#include <opencv2/features2d.hpp>
#include <opencv2/calib3d.hpp>
#include <cstring>
#include <cstdlib>
#include <cstdint>
#include <cmath>
#include <vector>

namespace {
struct FaceIndex {
    cv::Mat desc;
    cv::FlannBasedMatcher matcher;
    FaceIndex(const cv::Mat& d, int trees, int checks)
        : desc(d.clone()), matcher(cv::makePtr<cv::flann::KDTreeIndexParams>(trees), cv::makePtr<cv::flann::SearchParams>(checks)) {}
};
}

extern "C" {
void sb_face_free(void* p) { std::free(p); }

int sb_face_bgr2gray(const unsigned char* bgr, int w, int h, unsigned char* out) {
    if (!bgr || !out || w <= 0 || h <= 0) return -1;
    try {
        cv::Mat s(h, w, CV_8UC3, (void*)bgr);
        cv::Mat o(h, w, CV_8UC1, out);
        cv::cvtColor(s, o, cv::COLOR_BGR2GRAY);
        return o.data == out ? 0 : -2;
    } catch (...) {
        return -3;
    }
}

int sb_face_decode_gray(const unsigned char* buf, size_t len, unsigned char** out, int* w, int* h) {
    if (!buf || !out || !w || !h || len == 0) return -1;
    try {
        cv::Mat raw(1, (int)len, CV_8UC1, (void*)buf);
        cv::Mat m = cv::imdecode(raw, cv::IMREAD_GRAYSCALE);
        if (m.empty() || m.type() != CV_8UC1) return -2;
        if (!m.isContinuous()) m = m.clone();
        *out = (unsigned char*)std::malloc(m.total());
        if (!*out) return -4;
        std::memcpy(*out, m.data, m.total());
        *w = m.cols; *h = m.rows;
        return 0;
    } catch (...) {
        return -3;
    }
}

int sb_face_resize_area(const unsigned char* src, int w, int h, int ow, int oh, unsigned char* out) {
    if (!src || !out || w <= 0 || h <= 0 || ow <= 0 || oh <= 0) return -1;
    try {
        cv::Mat s(h, w, CV_8UC1, (void*)src);
        cv::Mat o(oh, ow, CV_8UC1, out);
        cv::resize(s, o, cv::Size(ow, oh), 0, 0, cv::INTER_AREA);
        return o.data == out ? 0 : -2;
    } catch (...) {
        return -3;
    }
}

int sb_face_clahe(const unsigned char* src, int w, int h, double clip, int tiles, unsigned char* out) {
    if (!src || !out || w <= 0 || h <= 0 || tiles <= 0) return -1;
    try {
        cv::Mat s(h, w, CV_8UC1, (void*)src);
        cv::Mat o(h, w, CV_8UC1, out);
        cv::createCLAHE(clip, cv::Size(tiles, tiles))->apply(s, o);
        return o.data == out ? 0 : -2;
    } catch (...) {
        return -3;
    }
}

int sb_face_sift(const unsigned char* gray, int w, int h, int nfeatures, float** pts, float** desc, int* dim, float** ang) {
    if (!gray || !pts || !desc || !dim || !ang || w <= 0 || h <= 0 || nfeatures < 0) return -1;
    *pts = nullptr; *desc = nullptr; *dim = 0; *ang = nullptr;
    try {
        cv::Mat g(h, w, CV_8UC1, (void*)gray);
        std::vector<cv::KeyPoint> kp;
        cv::Mat d;
        cv::SIFT::create(nfeatures)->detectAndCompute(g, cv::noArray(), kp, d);
        int n = (int)kp.size();
        if (n == 0) return 0;
        if (d.rows != n || d.type() != CV_32F) return -2;
        if (!d.isContinuous()) d = d.clone();
        *pts = (float*)std::malloc(sizeof(float) * 2 * n);
        *desc = (float*)std::malloc(sizeof(float) * d.total());
        *ang = (float*)std::malloc(sizeof(float) * n);
        if (!*pts || !*desc || !*ang) { std::free(*pts); std::free(*desc); std::free(*ang); *pts = nullptr; *desc = nullptr; *ang = nullptr; return -4; }
        for (int i = 0; i < n; i++) { (*pts)[2 * i] = kp[i].pt.x; (*pts)[2 * i + 1] = kp[i].pt.y; (*ang)[i] = kp[i].angle; }
        std::memcpy(*desc, d.ptr<float>(), sizeof(float) * d.total());
        *dim = d.cols;
        return n;
    } catch (...) {
        std::free(*pts); std::free(*desc); std::free(*ang); *pts = nullptr; *desc = nullptr; *ang = nullptr;
        return -3;
    }
}

int sb_face_grad(const unsigned char* gray, int w, int h, double blur, float* gx, float* gy) {
    if (!gray || !gx || !gy || w <= 0 || h <= 0 || !(blur > 0)) return -1;
    try {
        cv::Mat s(h, w, CV_8UC1, (void*)gray);
        cv::Mat f, b;
        s.convertTo(f, CV_32F);
        cv::GaussianBlur(f, b, cv::Size(0, 0), blur);
        cv::Mat ox(h, w, CV_32FC1, gx), oy(h, w, CV_32FC1, gy);
        cv::Sobel(b, ox, CV_32F, 1, 0, 3);
        cv::Sobel(b, oy, CV_32F, 0, 1, 3);
        return (ox.data == (uchar*)gx && oy.data == (uchar*)gy) ? 0 : -2;
    } catch (...) {
        return -3;
    }
}

int sb_face_warp_affine(const unsigned char* bgr, int w, int h, const double* M, int ow, int oh, int grey, unsigned char* out) {
    if (!bgr || !M || !out || w <= 0 || h <= 0 || ow <= 0 || oh <= 0) return -1;
    try {
        cv::Mat s(h, w, CV_8UC3, (void*)bgr);
        cv::Mat m(2, 3, CV_32F);
        for (int i = 0; i < 6; i++) m.at<float>(i / 3, i % 3) = (float)M[i];
        cv::Mat o(oh, ow, CV_8UC3, out);
        cv::warpAffine(s, o, m, cv::Size(ow, oh), cv::INTER_LINEAR, cv::BORDER_CONSTANT, cv::Scalar(grey, grey, grey));
        return o.data == out ? 0 : -2;
    } catch (...) {
        return -3;
    }
}

void* sb_face_index_new(const float* desc, int n, int dim, int trees, int checks, uint64_t* rng) {
    if (!desc || !rng || n < 1 || dim < 1 || trees < 1 || checks < 1) return nullptr;
    cv::RNG& r = cv::theRNG();
    uint64_t saved = r.state;
    try {
        r.state = *rng;
        cv::Mat d(n, dim, CV_32F, (void*)desc);
        FaceIndex* ix = new FaceIndex(d, trees, checks);
        ix->matcher.add(std::vector<cv::Mat>{ix->desc});
        ix->matcher.train();
        *rng = r.state;
        r.state = saved;
        return ix;
    } catch (...) {
        r.state = saved;
        return nullptr;
    }
}

void sb_face_index_free(void* ix) { delete (FaceIndex*)ix; }

int sb_face_index_knn(void* ix, const float* q, int nq, int dim, int* train, float* dist, int* count) {
    if (!ix || !q || !train || !dist || !count || nq < 1 || dim < 1) return -1;
    try {
        FaceIndex* f = (FaceIndex*)ix;
        if (dim != f->desc.cols) return -2;
        cv::Mat qm(nq, dim, CV_32F, (void*)q);
        std::vector<std::vector<cv::DMatch>> m;
        f->matcher.knnMatch(qm, m, 2);
        for (int i = 0; i < nq; i++) {
            count[i] = 0;
            train[2 * i] = train[2 * i + 1] = -1;
            dist[2 * i] = dist[2 * i + 1] = 0.f;
        }
        for (const auto& row : m) {
            if (row.empty()) continue;
            int i = row[0].queryIdx;
            if (i < 0 || i >= nq) return -4;
            int k = 0;
            for (const auto& d : row) {
                if (k >= 2) break;
                train[2 * i + k] = d.trainIdx; dist[2 * i + k] = d.distance; k++;
            }
            count[i] = k;
        }
        return 0;
    } catch (...) {
        return -3;
    }
}

int sb_face_homography(const float* src, const float* dst, int n, int method, double thresh, double* H, unsigned char* mask) {
    if (!src || !dst || !H || !mask || n < 0) return -1;
    try {
        cv::Mat s(n, 1, CV_32FC2, (void*)src), d(n, 1, CV_32FC2, (void*)dst);
        cv::Mat m;
        cv::Mat h = cv::findHomography(s, d, method, thresh, m);
        if (h.empty() || m.empty()) return 0;
        if (h.rows != 3 || h.cols != 3 || h.type() != CV_64F || (int)m.total() != n) return -2;
        for (int i = 0; i < 9; i++) H[i] = h.at<double>(i / 3, i % 3);
        cv::Mat m8; m.reshape(1, n).convertTo(m8, CV_8U);
        for (int i = 0; i < n; i++) mask[i] = m8.at<unsigned char>(i, 0);
        return 1;
    } catch (...) {
        return -3;
    }
}

int sb_face_affine_partial(const float* src, const float* dst, int n, double thresh, double* M, unsigned char* inl) {
    if (!src || !dst || !M || !inl || n < 0) return -1;
    try {
        cv::Mat s(n, 1, CV_32FC2, (void*)src), d(n, 1, CV_32FC2, (void*)dst);
        cv::Mat in;
        cv::Mat m = cv::estimateAffinePartial2D(s, d, in, cv::RANSAC, thresh);
        if (m.empty() || in.empty()) return 0;
        if (m.rows != 2 || m.cols != 3 || m.type() != CV_64F || (int)in.total() != n) return -2;
        for (int i = 0; i < 6; i++) M[i] = m.at<double>(i / 3, i % 3);
        cv::Mat i8; in.reshape(1, n).convertTo(i8, CV_8U);
        for (int i = 0; i < n; i++) inl[i] = i8.at<unsigned char>(i, 0);
        return 1;
    } catch (...) {
        return -3;
    }
}

int sb_face_perspective(const float* pts, int n, const double* H, float* out) {
    if (!pts || !H || !out || n < 1) return -1;
    try {
        cv::Mat s(n, 1, CV_32FC2, (void*)pts), o(n, 1, CV_32FC2, out);
        cv::Mat h(3, 3, CV_64F, (void*)H);
        cv::perspectiveTransform(s, o, h);
        return o.data == (unsigned char*)out ? 0 : -2;
    } catch (...) {
        return -3;
    }
}

int sb_face_transform(const float* pts, int n, const double* M, float* out) {
    if (!pts || !M || !out || n < 1) return -1;
    try {
        cv::Mat s(1, n, CV_32FC2, (void*)pts), o(1, n, CV_32FC2, out);
        cv::Mat m(2, 3, CV_64F, (void*)M);
        cv::transform(s, o, m);
        return o.data == (unsigned char*)out ? 0 : -2;
    } catch (...) {
        return -3;
    }
}

int sb_face_contour_area(const float* pts, int n, double* area) {
    if (!pts || !area || n < 0) return -1;
    try {
        cv::Mat s(n, 1, CV_32FC2, (void*)pts);
        *area = cv::contourArea(s);
        return 0;
    } catch (...) {
        return -3;
    }
}
}
