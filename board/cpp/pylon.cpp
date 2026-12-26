// pylon 으로 Basler USB 카메라를 다루는 함수.
// 열기(가운데 자르기, 자동 노출과 게인과 흰색, 연속 또는 소프트웨어 트리거),
// 읽기(실패한 화면은 건너뛰고 시간 한도를 둠), 노출과 게인과 온도, 기능 읽기와 쓰기, 카메라 이름.
// SB_HAVE_PYLON 이 없으면 같은 이름의 빈 함수가 된다.

#include <opencv2/core.hpp>
#include <opencv2/imgproc.hpp>
#include <algorithm>
#include <cstdint>
#include <cmath>
#include <cstdio>
#include <string>

#ifdef SB_HAVE_PYLON
#include <pylon/PylonIncludes.h>
#include <chrono>
#include <exception>
#include <memory>
#include <mutex>
#include <stdexcept>

namespace {
const int DEFAULT_W = 2048;
const int DEFAULT_H = 1536;

void init_once() {
    static std::once_flag once;
    std::call_once(once, [] { Pylon::PylonInitialize(); });
}

const long BUDGET_MS = 3000;
const long SKIP_LOG_MS = 10000;

struct Cam {
    Pylon::CInstantCamera cam;
    bool trigger = false;
    unsigned long long skipped = 0;
    unsigned long long skipped_logged = 0;
    std::chrono::steady_clock::time_point last_log = std::chrono::steady_clock::now();
    std::chrono::steady_clock::time_point temp_log{};
};

long ms_since(std::chrono::steady_clock::time_point t) {
    return (long)std::chrono::duration_cast<std::chrono::milliseconds>(std::chrono::steady_clock::now() - t).count();
}

void log_skipped(Cam* c, const Pylon::CGrabResultPtr& r) {
    if (c->skipped == c->skipped_logged || ms_since(c->last_log) < SKIP_LOG_MS) return;
    std::fprintf(stderr, "[pylon] 실패한 사진 %llu장 건너뜀 (열린 뒤 모두 %llu장, 마지막: %s)\n", c->skipped - c->skipped_logged, c->skipped,
                 r.IsValid() ? r->GetErrorDescription().c_str() : "");
    c->skipped_logged = c->skipped;
    c->last_log = std::chrono::steady_clock::now();
}

const long TEMP_LOG_MS = 60000;
void log_temp(Cam* c) {
    if (ms_since(c->temp_log) < TEMP_LOG_MS) return;
    c->temp_log = std::chrono::steady_clock::now();
    try {
        GenApi::CFloatPtr t = c->cam.GetNodeMap().GetNode("DeviceTemperature");
        if (t.IsValid() && GenApi::IsReadable(t)) std::fprintf(stderr, "[pylon] 카메라 온도 %.1f도\n", t->GetValue());
    } catch (...) {
    }
}

void note(const std::string& s) {
    static std::mutex m;
    static std::string last;
    std::lock_guard<std::mutex> g(m);
    if (s == last) return;
    last = s;
    std::fprintf(stderr, "[pylon] %s\n", s.c_str());
}

void try_enum(GenApi::INodeMap& nm, const char* name, const char* value) {
    try { Pylon::CEnumParameter(nm, name).TrySetValue(value); } catch (...) {}
}
void try_bool(GenApi::INodeMap& nm, const char* name, bool value) {
    try { Pylon::CBooleanParameter(nm, name).TrySetValue(value); } catch (...) {}
}
void try_float(GenApi::INodeMap& nm, const char* name, double value) {
    try { Pylon::CFloatParameter(nm, name).TrySetValue(value, Pylon::FloatValueCorrection_ClipToRange); } catch (...) {}
}
void try_int(GenApi::INodeMap& nm, const char* name, int64_t value) {
    try { Pylon::CIntegerParameter(nm, name).TrySetValue(value, Pylon::IntegerValueCorrection_Nearest); } catch (...) {}
}

int64_t read_int(GenApi::INodeMap& nm, const char* name, int64_t fallback) {
    try {
        Pylon::CIntegerParameter p(nm, name);
        if (p.IsReadable()) return p.GetValue();
    } catch (...) {}
    return fallback;
}

struct Crop {
    int64_t w = 0, h = 0, x = 0, y = 0;
};

Crop center_crop(GenApi::INodeMap& nm, int want_w, int want_h) {
    const bool strict = want_w > 0 && want_h > 0;
    if (!strict) {
        want_w = DEFAULT_W;
        want_h = DEFAULT_H;
    }
    try_int(nm, "OffsetX", 0);
    try_int(nm, "OffsetY", 0);
    const std::string size = std::to_string(want_w) + "x" + std::to_string(want_h);
    if (strict) {
        try {
            Pylon::CIntegerParameter(nm, "Width").SetValue(want_w);
            Pylon::CIntegerParameter(nm, "Height").SetValue(want_h);
        } catch (const GenICam::GenericException& e) {
            throw std::runtime_error("카메라가 크기 " + size + " 를 받지 않음: " + e.GetDescription());
        }
    } else {
        try_int(nm, "Width", want_w);
        try_int(nm, "Height", want_h);
    }
    try {
        Pylon::CIntegerParameter w(nm, "Width"), h(nm, "Height");
        const int64_t wmax = read_int(nm, "WidthMax", w.IsReadable() ? w.GetMax() : 0);
        const int64_t hmax = read_int(nm, "HeightMax", h.IsReadable() ? h.GetMax() : 0);
        const int64_t x = std::max<int64_t>(0, (wmax - w.GetValue()) / 2) & ~int64_t(1);
        const int64_t y = std::max<int64_t>(0, (hmax - h.GetValue()) / 2) & ~int64_t(1);
        if (strict) {
            Pylon::CIntegerParameter(nm, "OffsetX").SetValue(x);
            Pylon::CIntegerParameter(nm, "OffsetY").SetValue(y);
        } else {
            try_int(nm, "OffsetX", x);
            try_int(nm, "OffsetY", y);
        }
    } catch (const GenICam::GenericException& e) {
        if (strict) throw std::runtime_error("크기 " + size + " 의 가운데 시작을 걸 수 없음: " + e.GetDescription());
    } catch (...) {
        if (strict) throw std::runtime_error("크기 " + size + " 의 가운데 시작을 걸 수 없음");
    }
    Crop c;
    c.w = read_int(nm, "Width", 0);
    c.h = read_int(nm, "Height", 0);
    c.x = read_int(nm, "OffsetX", 0);
    c.y = read_int(nm, "OffsetY", 0);
    return c;
}

cv::Mat* to_bgr(Pylon::EPixelType t, const cv::Mat& raw) {
    int code = -1;
    switch (t) {
        case Pylon::PixelType_BayerRG8: code = cv::COLOR_BayerBG2BGR; break;
        case Pylon::PixelType_BayerBG8: code = cv::COLOR_BayerRG2BGR; break;
        case Pylon::PixelType_BayerGR8: code = cv::COLOR_BayerGB2BGR; break;
        case Pylon::PixelType_BayerGB8: code = cv::COLOR_BayerGR2BGR; break;
        case Pylon::PixelType_Mono8: code = cv::COLOR_GRAY2BGR; break;
        default: return nullptr;
    }
    std::unique_ptr<cv::Mat> m(new cv::Mat());
    cv::cvtColor(raw, *m, code);
    return m.release();
}

bool request_one(Cam* c) {
    try {
        if (!c->cam.IsGrabbing()) {
            note("받기가 멈춤 (요청 모드)");
            return false;
        }
        if (!c->cam.WaitForFrameTriggerReady(1000, Pylon::TimeoutHandling_Return)) {
            note("카메라가 요청을 받을 준비가 되지 않음 (1000ms)");
            return false;
        }
        c->cam.ExecuteSoftwareTrigger();
        return true;
    } catch (const GenICam::GenericException& e) {
        note(std::string("요청 오류: ") + e.GetDescription());
    } catch (const std::exception& e) {
        note(std::string("요청 오류: ") + e.what());
    } catch (...) {
        note("요청 오류");
    }
    return false;
}
}

extern "C" {
void* sb_pylon_open2(int fps, const char* serial, int trigger, int width, int height, const char* pixfmt, double fps_over);

void* sb_pylon_open(int fps, const char* serial, int trigger, int width, int height) {
    return sb_pylon_open2(fps, serial, trigger, width, height, nullptr, 0.0);
}

void* sb_pylon_open2(int fps, const char* serial, int trigger, int width, int height, const char* pixfmt, double fps_over) {
    if (!trigger && (fps < 1 || fps > 1000)) return nullptr;
    const bool default_size = width == 0 && height == 0;
    const bool even_size = width > 0 && height > 0 && width % 2 == 0 && height % 2 == 0;
    if (!default_size && !even_size) return nullptr;
    Cam* c = nullptr;
    try {
        init_once();
        Pylon::CDeviceInfo want;
        want.SetDeviceClass(Pylon::BaslerUsbDeviceClass);
        if (serial && *serial) want.SetSerialNumber(serial);
        Pylon::IPylonDevice* dev = Pylon::CTlFactory::GetInstance().CreateFirstDevice(want);
        c = new Cam();
        c->cam.Attach(dev);
        c->cam.Open();
        GenApi::INodeMap& nm = c->cam.GetNodeMap();
        if (pixfmt && *pixfmt) {
            try {
                Pylon::CEnumParameter(nm, "PixelFormat").SetValue(pixfmt);
            } catch (const GenICam::GenericException& e) {
                throw std::runtime_error(std::string("카메라가 화소 형식 ") + pixfmt + " 을 받지 않음: " + e.GetDescription());
            }
        } else {
            try_enum(nm, "PixelFormat", "BayerRG8");
        }
        const Crop crop = center_crop(nm, width, height);
        try_enum(nm, "ExposureAuto", "Continuous");
        try_enum(nm, "GainAuto", "Continuous");
        try_enum(nm, "BalanceWhiteAuto", "Continuous");
        c->cam.MaxNumBuffer = 10;
        if (trigger) {
            c->trigger = true;
            try_bool(nm, "AcquisitionFrameRateEnable", false);
            try_enum(nm, "TriggerSelector", "FrameStart");
            try_enum(nm, "TriggerMode", "On");
            try_enum(nm, "TriggerSource", "Software");
            bool armed = false;
            try {
                armed = Pylon::CEnumParameter(nm, "TriggerMode").GetValue() == "On" && Pylon::CEnumParameter(nm, "TriggerSource").GetValue() == "Software";
            } catch (...) {}
            if (!armed) throw std::runtime_error("요청 모드를 걸 수 없음 (TriggerMode On, TriggerSource Software 가 되지 않음)");
            c->cam.StartGrabbing(Pylon::GrabStrategy_OneByOne);
        } else {
            try_enum(nm, "TriggerSelector", "FrameStart");
            try_enum(nm, "TriggerMode", "Off");
            try_bool(nm, "AcquisitionFrameRateEnable", true);
            const double rate = fps_over > 0.0 && fps_over <= 1000.0 ? fps_over : (double)fps;
            try_float(nm, "AcquisitionFrameRate", rate);
            try_float(nm, "AcquisitionFrameRateAbs", rate);
            c->cam.StartGrabbing(Pylon::GrabStrategy_LatestImageOnly);
        }
        const Pylon::CDeviceInfo& info = c->cam.GetDeviceInfo();
        note(std::string("열림: ") + info.GetModelName().c_str() + " " + info.GetSerialNumber().c_str() + " " + std::to_string(crop.w) + "x" + std::to_string(crop.h) +
             " (가운데, 시작 " + std::to_string(crop.x) + "," + std::to_string(crop.y) + ") " + (trigger ? std::string("요청 모드") : std::to_string(fps) + "장/초") +
             (pixfmt && *pixfmt ? std::string(" ") + pixfmt : std::string()) + (!trigger && fps_over > 0.0 ? " (튜닝 " + std::to_string(fps_over) + "장/초)" : std::string()));
        return c;
    } catch (const GenICam::GenericException& e) {
        note(std::string("열 수 없음: ") + e.GetDescription());
    } catch (const std::exception& e) {
        note(std::string("열 수 없음: ") + e.what());
    } catch (...) {
        note("열 수 없음");
    }
    if (c) {
        if (c->trigger) {
            try {
                if (c->cam.IsOpen()) {
                    try_enum(c->cam.GetNodeMap(), "TriggerSelector", "FrameStart");
                    try_enum(c->cam.GetNodeMap(), "TriggerMode", "Off");
                }
            } catch (...) {}
        }
        try { c->cam.DestroyDevice(); } catch (...) {}
        delete c;
    }
    return nullptr;
}

void* sb_pylon_read(void* cam, int* w, int* h) {
    Cam* c = static_cast<Cam*>(cam);
    if (!c) return nullptr;
    try {
        const auto start = std::chrono::steady_clock::now();
        Pylon::CGrabResultPtr r;
        for (;;) {
            if (!c->cam.IsGrabbing()) {
                note("받기가 멈춤");
                return nullptr;
            }
            const long left = BUDGET_MS - ms_since(start);
            if (left <= 0) {
                note("좋은 화면이 오지 않음 (" + std::to_string(BUDGET_MS) + "ms)");
                return nullptr;
            }
            r.Release();
            if (!c->cam.RetrieveResult((unsigned int)left, r, Pylon::TimeoutHandling_Return) || !r.IsValid()) continue;
            if (r->GrabSucceeded()) break;
            c->skipped++;
            log_skipped(c, r);
            if (c->trigger && !request_one(c)) return nullptr;
        }
        log_temp(c);
        const int cols = (int)r->GetWidth(), rows = (int)r->GetHeight();
        if (cols <= 0 || rows <= 0 || !r->GetBuffer()) return nullptr;
        const size_t step = (size_t)cols + r->GetPaddingX();
        const cv::Mat raw(rows, cols, CV_8UC1, r->GetBuffer(), step);
        cv::Mat* m = to_bgr(r->GetPixelType(), raw);
        if (!m) {
            note("받지 않는 화소 형식");
            return nullptr;
        }
        *w = m->cols; *h = m->rows;
        return m;
    } catch (const GenICam::GenericException& e) {
        note(std::string("읽기 오류: ") + e.GetDescription());
    } catch (const std::exception& e) {
        note(std::string("읽기 오류: ") + e.what());
    } catch (...) {
        note("읽기 오류");
    }
    return nullptr;
}

void sb_pylon_close(void* cam) {
    Cam* c = static_cast<Cam*>(cam);
    if (!c) return;
    if (c->skipped) std::fprintf(stderr, "[pylon] 닫음: 열린 동안 실패한 사진 %llu장 건너뜀\n", c->skipped);
    try { c->cam.StopGrabbing(); } catch (...) {}
    if (c->trigger) {
        try {
            GenApi::INodeMap& nm = c->cam.GetNodeMap();
            try_enum(nm, "TriggerSelector", "FrameStart");
            try_enum(nm, "TriggerMode", "Off");
        } catch (...) {}
    }
    try { c->cam.Close(); } catch (...) {}
    try { c->cam.DestroyDevice(); } catch (...) {}
    try { delete c; } catch (...) {}
}

int sb_pylon_request(void* cam) {
    Cam* c = static_cast<Cam*>(cam);
    if (!c || !c->trigger) return 0;
    return request_one(c) ? 1 : 0;
}

unsigned long long sb_pylon_skipped(void* cam) {
    Cam* c = static_cast<Cam*>(cam);
    return c ? c->skipped : 0;
}

int sb_pylon_stats(void* cam, double* exposure_us, double* gain_db, double* temp_c) {
    Cam* c = static_cast<Cam*>(cam);
    if (!c) return 0;
    int bits = 0;
    try {
        GenApi::INodeMap& nm = c->cam.GetNodeMap();
        auto read = [&nm](const char* name, double* out) {
            try {
                GenApi::CFloatPtr p = nm.GetNode(name);
                if (p.IsValid() && GenApi::IsReadable(p)) {
                    *out = p->GetValue();
                    return true;
                }
            } catch (...) {
            }
            return false;
        };
        if (exposure_us && (read("ExposureTime", exposure_us) || read("ExposureTimeAbs", exposure_us))) bits |= 1;
        if (gain_db && (read("Gain", gain_db) || read("GainAbs", gain_db))) bits |= 2;
        if (temp_c && read("DeviceTemperature", temp_c)) bits |= 4;
    } catch (...) {
    }
    return bits;
}

namespace {
void put_text(char* buf, int n, const std::string& s) {
    if (!buf || n <= 0) return;
    const size_t k = std::min(s.size(), (size_t)(n - 1));
    std::copy(s.begin(), s.begin() + k, buf);
    buf[k] = 0;
}
}

int sb_pylon_feature(void* cam, const char* name, double* out, char* text, int text_n) {
    Cam* c = static_cast<Cam*>(cam);
    if (!c || !name || !out) return 0;
    put_text(text, text_n, "");
    try {
        GenApi::INode* n = c->cam.GetNodeMap().GetNode(name);
        if (!n || !GenApi::IsImplemented(n)) return 0;
        const bool r = GenApi::IsReadable(n), w = GenApi::IsWritable(n);
        int flags = (r ? 16 : 0) | (w ? 32 : 0);
        switch (n->GetPrincipalInterfaceType()) {
            case GenApi::intfIInteger: {
                GenApi::CIntegerPtr p(n);
                flags |= 1;
                if (r) { out[0] = (double)p->GetValue(); out[1] = (double)p->GetMin(); out[2] = (double)p->GetMax(); out[3] = (double)p->GetInc(); }
                break;
            }
            case GenApi::intfIFloat: {
                GenApi::CFloatPtr p(n);
                flags |= 2;
                if (r) { out[0] = p->GetValue(); out[1] = p->GetMin(); out[2] = p->GetMax(); out[3] = p->HasInc() ? p->GetInc() : 0.0; }
                break;
            }
            case GenApi::intfIEnumeration: {
                GenApi::CEnumerationPtr p(n);
                flags |= 3;
                std::string s;
                if (r) {
                    GenApi::IEnumEntry* cur = p->GetCurrentEntry();
                    if (cur) s = cur->GetSymbolic().c_str();
                }
                GenApi::NodeList_t es;
                p->GetEntries(es);
                for (GenApi::INode* e : es) {
                    if (!GenApi::IsAvailable(e)) continue;
                    GenApi::CEnumEntryPtr en(e);
                    s += "\n";
                    s += en->GetSymbolic().c_str();
                }
                put_text(text, text_n, s);
                break;
            }
            case GenApi::intfIBoolean: {
                GenApi::CBooleanPtr p(n);
                flags |= 4;
                if (r) out[0] = p->GetValue() ? 1.0 : 0.0;
                break;
            }
            default:
                return 0;
        }
        return flags;
    } catch (...) {
    }
    return 0;
}

int sb_pylon_set(void* cam, const char* name, double num, const char* text, char* err, int err_n) {
    Cam* c = static_cast<Cam*>(cam);
    put_text(err, err_n, "");
    if (!c || !name) {
        put_text(err, err_n, "카메라가 열려 있지 않음");
        return 0;
    }
    try {
        GenApi::INode* n = c->cam.GetNodeMap().GetNode(name);
        if (!n || !GenApi::IsImplemented(n)) {
            put_text(err, err_n, std::string("이 카메라에 없는 기능: ") + name);
            return 0;
        }
        if (!GenApi::IsWritable(n)) {
            put_text(err, err_n, "지금은 쓸 수 없음 (다른 값이 막고 있음)");
            return 0;
        }
        if (text) {
            GenApi::CEnumerationPtr p(n);
            if (!p.IsValid()) {
                put_text(err, err_n, "고르기 칸이 아님");
                return 0;
            }
            p->FromString(text);
            return 1;
        }
        switch (n->GetPrincipalInterfaceType()) {
            case GenApi::intfIInteger: GenApi::CIntegerPtr(n)->SetValue((int64_t)std::llround(num)); return 1;
            case GenApi::intfIFloat: GenApi::CFloatPtr(n)->SetValue(num); return 1;
            case GenApi::intfIBoolean: GenApi::CBooleanPtr(n)->SetValue(num != 0.0); return 1;
            default: put_text(err, err_n, "수를 쓸 수 없는 칸"); return 0;
        }
    } catch (const GenICam::GenericException& e) {
        put_text(err, err_n, e.GetDescription());
    } catch (const std::exception& e) {
        put_text(err, err_n, e.what());
    } catch (...) {
        put_text(err, err_n, "알 수 없는 오류");
    }
    return 0;
}

int sb_pylon_name(void* cam, char* text, int text_n) {
    Cam* c = static_cast<Cam*>(cam);
    put_text(text, text_n, "");
    if (!c) return 0;
    try {
        const Pylon::CDeviceInfo& info = c->cam.GetDeviceInfo();
        std::string s = info.GetVendorName().c_str();
        const std::string m = info.GetModelName().c_str();
        if (!s.empty() && !m.empty()) s += " ";
        s += m;
        if (s.empty()) return 0;
        put_text(text, text_n, s);
        return 1;
    } catch (...) {
    }
    return 0;
}

int sb_pylon_built(void) { return 1; }
}

#else

extern "C" {
void* sb_pylon_open(int, const char*, int, int, int) { return nullptr; }
void* sb_pylon_open2(int, const char*, int, int, int, const char*, double) { return nullptr; }
int sb_pylon_feature(void*, const char*, double*, char* text, int text_n) { if (text && text_n > 0) text[0] = 0; return 0; }
int sb_pylon_set(void*, const char*, double, const char*, char* err, int err_n) { if (err && err_n > 0) err[0] = 0; return 0; }
void* sb_pylon_read(void*, int*, int*) { return nullptr; }
void sb_pylon_close(void*) {}
int sb_pylon_request(void*) { return 0; }
unsigned long long sb_pylon_skipped(void*) { return 0; }
int sb_pylon_stats(void*, double*, double*, double*) { return 0; }
int sb_pylon_name(void*, char* text, int text_n) { if (text && text_n > 0) text[0] = 0; return 0; }
int sb_pylon_built(void) { return 0; }
}

#endif
