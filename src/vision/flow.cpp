#if __has_include(<opencv2/features.hpp>)
#include <opencv2/features.hpp>
#endif
#include <opencv2/imgproc.hpp>
#include <opencv2/video/tracking.hpp>
#include <algorithm>
#include <array>
#include <cmath>
#include <vector>

namespace {
using Point = cv::Point2f;
struct Match { Point p, q, delta; };

float median(std::vector<float>& values) {
    auto mid = values.begin() + values.size() / 2;
    std::nth_element(values.begin(), mid, values.end());
    return *mid;
}

// Compare local contrast, allowing the exposure to change between frames.
float error(const cv::Mat& a, const cv::Mat& b, Point p, Point q) {
    std::array<float, 49> differences;
    float sum = 0;
    int i = 0;
    for (int y = -3; y <= 3; ++y) {
        auto row = a.ptr<unsigned char>(cvRound(p.y) + y) + cvRound(p.x);
        auto next = b.ptr<unsigned char>(cvRound(q.y) + y) + cvRound(q.x);
        for (int x = -3; x <= 3; ++x)
            sum += differences[i++] = row[x] - next[x];
    }
    float total = 0;
    for (float v : differences) total += std::abs(v - sum / 49);
    return total / 49;
}

bool inside(Point p) {
    return p.x >= 3 && p.y >= 3 && p.x < 316.5 && p.y < 176.5;
}
}

// Return 0 for insufficient background coverage, 1 for background only,
// 2 for a coherent local group. Inputs are active crops of packed BGR frames.
extern "C" int lumo_flow(const unsigned char* old, const unsigned char* now,
                         int width, int height, int stride, float predicted_x, float predicted_y,
                         float* result) noexcept {
    try {
        auto gray = [&](const unsigned char* data) {
            cv::Mat input(height, width, CV_8UC3, const_cast<unsigned char*>(data), stride);
            cv::Mat scaled, output;
            cv::resize(input, scaled, {320, 180}, 0, 0, cv::INTER_AREA);
            cv::cvtColor(scaled, output, cv::COLOR_BGR2GRAY);
            return output;
        };
        auto a = gray(old), b = gray(now);
        std::vector<Point> p, q, back;
        cv::goodFeaturesToTrack(a, p, 400, 0.006, 5);
        if (p.size() < 12) return 0;
        std::vector<unsigned char> ok, rev;
        cv::calcOpticalFlowPyrLK(a, b, p, q, ok, cv::noArray(), {15, 15}, 2);
        cv::calcOpticalFlowPyrLK(b, a, q, back, rev, cv::noArray(), {15, 15}, 2);
        std::vector<Match> matches;
        std::vector<float> dx, dy;
        std::array<bool, 12> cells{};
        for (size_t i = 0; i < p.size(); ++i) {
            if (!ok[i] || !rev[i] || !inside(p[i]) || !inside(q[i]) ||
                cv::norm(back[i] - p[i]) >= 1) continue;
            Point d = q[i] - p[i];
            matches.push_back({p[i], q[i], d});
            dx.push_back(d.x);
            dy.push_back(d.y);
            cells[int(p[i].y / 60) * 4 + int(p[i].x / 80)] = true;
        }
        if (matches.size() < 12 || std::count(cells.begin(), cells.end(), true) < 5) return 0;
        Point pan(median(dx), median(dy));
        result[0] = pan.x / 320;
        result[1] = pan.y / 180;
        float brightness = float(cv::mean(a)[0]);
        float margin = std::clamp(brightness * .02f, .4f, 1.5f);
        // Admit slow motion only with extra support on a dim, steady background.
        bool slow = brightness < 60 && cv::norm(pan) < .5;
        float minimum = slow ? .8f : 1.5f;
        std::vector<Match> moving;
        for (auto m : matches) {
            auto speed = cv::norm(m.delta - pan);
            if (speed < minimum || speed > 32 || cv::norm(m.delta) < (slow ? .8 : 1.25) ||
                !inside(m.p + pan)) continue;
            if (error(a, b, m.p, m.q) + margin < .8 * error(a, b, m.p, m.p + pan))
                moving.push_back(m);
        }
        int best = 0;
        for (auto center : moving) {
            int count = 0;
            Point position, delta;
            for (auto m : moving) {
                if (cv::norm(m.q - center.q) < 24 && cv::norm(m.delta - center.delta) < 2.5) {
                    ++count;
                    position += m.q;
                    delta += m.delta;
                }
            }
            if (count < 3) continue;
            Point mean = delta * (1.f / count);
            bool subtle = cv::norm(mean - pan) < 1.5 || cv::norm(mean) < 1.25;
            if (subtle && (!slow || count < 5)) continue;
            float x = (position.x / count + .5f) / 320;
            float y = (position.y / count + .5f) / 180;
            int score = count;
            if (std::hypot(x - predicted_x, y - predicted_y) < .09f) score *= 2;
            if (score <= best) continue;
            best = score;
            result[2] = x;
            result[3] = y;
            result[6] = subtle ? .075f : .1f;
            result[4] = delta.x / count / 320;
            result[5] = delta.y / count / 180;
        }
        return best ? 2 : 1;
    } catch (...) {
        return 0;
    }
}
