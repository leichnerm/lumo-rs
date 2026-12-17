#if __has_include(<opencv2/geometry/2d.hpp>)
#include <opencv2/geometry/2d.hpp>
#endif
#include <opencv2/core.hpp>
#include <opencv2/imgcodecs.hpp>
#include <opencv2/imgproc.hpp>
#include <opencv2/videoio.hpp>
#include <algorithm>
#include <memory>
#include <vector>

struct Capture {
    cv::VideoCapture source;
    cv::Mat frame;
};

extern "C" const char* lumo_cv_version() noexcept { return CV_VERSION; }

extern "C" bool lumo_nv12_bgr(const unsigned char* y, const unsigned char* uv,
                              int width, int height, int y_stride, int uv_stride,
                              unsigned char* bgr) noexcept {
    try {
        const cv::Mat luma(height, width, CV_8UC1, const_cast<unsigned char*>(y), y_stride);
        const cv::Mat chroma(height / 2, width / 2, CV_8UC2, const_cast<unsigned char*>(uv), uv_stride);
        cv::Mat output(height, width, CV_8UC3, bgr);
        cv::cvtColorTwoPlane(luma, chroma, output, cv::COLOR_YUV2BGR_NV12);
        return true;
    } catch (...) {
        return false;
    }
}

extern "C" Capture* lumo_open(const char* path, int index, int width, int height, int fps) noexcept {
    try {
        auto capture = std::make_unique<Capture>();
        auto& source = capture->source;
        if (path) {
#ifdef __APPLE__
            if (!source.open(path, cv::CAP_AVFOUNDATION)) return nullptr;
#else
            if (!source.open(path, cv::CAP_FFMPEG)) return nullptr;
#endif
        } else {
#ifdef __APPLE__
            if (!source.open(index, cv::CAP_AVFOUNDATION)) return nullptr;
#else
            if (!source.open(index, cv::CAP_V4L2)) return nullptr;
#endif
            source.set(cv::CAP_PROP_FRAME_WIDTH, width);
            source.set(cv::CAP_PROP_FRAME_HEIGHT, height);
            source.set(cv::CAP_PROP_FPS, fps);
        }
        return capture.release();
    } catch (...) { return nullptr; }
}

extern "C" void lumo_close(Capture* capture) noexcept { delete capture; }

extern "C" double lumo_fps(Capture* capture) noexcept {
    try { return capture->source.get(cv::CAP_PROP_FPS); }
    catch (...) { return -1; }
}

extern "C" int lumo_read(Capture* capture, unsigned char* buffer, const unsigned char** data, int* width, int* height) noexcept {
    try {
        // A backend may replace the supplied Mat on a format change.
        cv::Mat frame;
        if (buffer) frame = cv::Mat(*height, *width, CV_8UC3, buffer);
        if (!capture->source.read(frame) || frame.empty()) return 0;
        if (frame.type() != CV_8UC3 || frame.cols > 7680 || frame.rows > 4320) return -1;
        if (frame.cols <= 0 || frame.rows <= 0) return -1;
        if (frame.data == buffer) {
            if (frame.cols != *width || frame.rows != *height || !frame.isContinuous()) return -1;
            return 2;
        }
        capture->frame = frame.isContinuous() ? frame : frame.clone();
        *data = capture->frame.ptr();
        *width = frame.cols;
        *height = frame.rows;
        return 1;
    } catch (...) { return -1; }
}

extern "C" std::vector<unsigned char>* lumo_jpeg(const unsigned char* pixels, int width, int height,
                                                 const unsigned char** data, size_t* length) noexcept {
    try {
        const cv::Mat input(height, width, CV_8UC3, const_cast<unsigned char*>(pixels));
        cv::Mat scaled;
        if (width > 960) cv::resize(input, scaled, cv::Size(960, std::max(1, height * 960 / width)), 0, 0, cv::INTER_AREA);
        auto bytes = std::make_unique<std::vector<unsigned char>>();
        if (!cv::imencode(".jpg", scaled.empty() ? input : scaled, *bytes, {cv::IMWRITE_JPEG_QUALITY, 78})) return nullptr;
        *data = bytes->data();
        *length = bytes->size();
        return bytes.release();
    } catch (...) { return nullptr; }
}

extern "C" void lumo_free_jpeg(std::vector<unsigned char>* bytes) noexcept { delete bytes; }

extern "C" bool lumo_transform(const float* corners, double* matrix) noexcept {
    try {
        const double unit[4][2] = {{0, 0}, {1, 0}, {1, 1}, {0, 1}};
        cv::Mat coefficients = cv::Mat::zeros(8, 8, CV_64F);
        cv::Mat values(8, 1, CV_64F);
        cv::Mat solution;
        for (int i = 0; i < 4; ++i) {
            const auto [u, v] = unit[i];
            const double x = corners[2 * i], y = corners[2 * i + 1];
            double* row_x = coefficients.ptr<double>(2 * i);
            double* row_y = coefficients.ptr<double>(2 * i + 1);
            row_x[0] = row_y[3] = u;
            row_x[1] = row_y[4] = v;
            row_x[2] = row_y[5] = 1;
            row_x[6] = -x * u;
            row_x[7] = -x * v;
            row_y[6] = -y * u;
            row_y[7] = -y * v;
            values.at<double>(2 * i) = x;
            values.at<double>(2 * i + 1) = y;
        }
        if (!cv::solve(coefficients, values, solution, cv::DECOMP_LU) || !cv::checkRange(solution)) return false;
        std::copy_n(solution.ptr<double>(), 8, matrix);
        matrix[8] = 1;
        return true;
    } catch (...) { return false; }
}

extern "C" bool lumo_warp(const unsigned char* input, int width, int height,
                          unsigned char* output, int out_width, int out_height,
                          const double* matrix) noexcept {
    try {
        const cv::Mat source(height, width, CV_8UC3, const_cast<unsigned char*>(input));
        cv::Mat target(out_height, out_width, CV_8UC3, output);
        const cv::Mat transform(3, 3, CV_64F, const_cast<double*>(matrix));
        constexpr int flags = cv::INTER_LINEAR | cv::WARP_INVERSE_MAP;
#if CV_VERSION_MAJOR >= 5
        // Constant homogeneous denominator. Keep endpoint alignment and border sampling.
        if (matrix[6] == 0 && matrix[7] == 0 && matrix[8] == 1) {
            cv::warpAffine(source, target, transform.rowRange(0, 2), target.size(), flags, cv::BORDER_REPLICATE);
            return true;
        }
#endif
        cv::warpPerspective(source, target, transform, target.size(), flags, cv::BORDER_REPLICATE);
        return true;
    } catch (...) { return false; }
}

#include <sys/resource.h>
#ifdef __APPLE__
#include <mach/mach.h>
#else
#include <cstdio>
#include <unistd.h>
#endif

extern "C" double lumo_process_usage(double* rss) noexcept {
    *rss = 0;
#ifdef __APPLE__
    mach_task_basic_info_data_t info{};
    mach_msg_type_number_t count = MACH_TASK_BASIC_INFO_COUNT;
    if (task_info(mach_task_self(), MACH_TASK_BASIC_INFO,
                  reinterpret_cast<task_info_t>(&info), &count) == KERN_SUCCESS)
        *rss = info.resident_size;
#else
    if (auto* file = std::fopen("/proc/self/statm", "r")) {
        long pages;
        if (std::fscanf(file, "%*s %ld", &pages) == 1)
            *rss = double(pages) * sysconf(_SC_PAGESIZE);
        std::fclose(file);
    }
#endif
    rusage usage{};
    if (getrusage(RUSAGE_SELF, &usage)) return -1;
    return usage.ru_utime.tv_sec + usage.ru_stime.tv_sec +
           (usage.ru_utime.tv_usec + usage.ru_stime.tv_usec) / 1e6;
}

// A white target with four dark inset markers, in clockwise screen order.
extern "C" bool lumo_target(const unsigned char* pixels, int width, int height,
                             double* corners) noexcept {
    try {
        cv::Mat gray, mask;
        cv::cvtColor(cv::Mat(height, width, CV_8UC3, const_cast<unsigned char*>(pixels)),
                     gray, cv::COLOR_BGR2GRAY);
        for (int threshold : {160, 100, 210}) {
            cv::threshold(gray, mask, threshold, 255, cv::THRESH_BINARY);
            std::vector<std::vector<cv::Point>> contours;
            cv::findContours(mask, contours, cv::RETR_LIST, cv::CHAIN_APPROX_SIMPLE);
            for (const auto& contour : contours) {
                if (cv::contourArea(contour) < width * height * 0.04) continue;
                std::vector<cv::Point> quad;
                cv::approxPolyDP(contour, quad, cv::arcLength(contour, true) * 0.015, true);
                if (quad.size() != 4 || !cv::isContourConvex(quad)) continue;
                if (cv::contourArea(quad, true) < 0) std::reverse(quad.begin(), quad.end());
                auto first = std::min_element(quad.begin(), quad.end(), [](auto a, auto b) {
                    return a.x + a.y < b.x + b.y;
                });
                std::rotate(quad.begin(), first, quad.end());
                cv::Point2f src[4], dst[] = {{0,0},{159,0},{159,89},{0,89}};
                for (int i = 0; i < 4; ++i) src[i] = quad[i];
                cv::Mat sample;
                cv::warpPerspective(gray, sample, cv::getPerspectiveTransform(src, dst), {160,90});
                auto level = [&](int x, int y) {
                    return cv::mean(sample(cv::Rect(x-2, y-2, 5, 5)))[0];
                };
                double white = level(80,45);
                if (white < 100 || level(16,12) > white * .5 || level(143,12) > white * .5 ||
                    level(143,77) > white * .5 || level(16,77) > white * .5 ||
                    level(80,12) > white * .5 || level(80,77) < white * .75) continue;
                for (int i = 0; i < 4; ++i) {
                    corners[2*i] = quad[i].x / double(width-1);
                    corners[2*i+1] = quad[i].y / double(height-1);
                }
                return true;
            }
        }
    } catch (...) {}
    return false;
}
