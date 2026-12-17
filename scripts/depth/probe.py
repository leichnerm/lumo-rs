"""Local motion experiment. Keep corrected preview frames in RAM only."""

import sys
from time import perf_counter

import coremltools as ct
import cv2 as cv
import numpy as np
from PIL import Image


def capture(count):
    stream = cv.VideoCapture("http://127.0.0.1:8080/api/preview/corrected")
    frames, times = [], []
    try:
        for _ in range(count):
            ok, frame = stream.read()
            if not ok:
                raise RuntimeError("Corrected preview unavailable")
            times.append(perf_counter())
            frames.append(cv.resize(frame, (320, 180), interpolation=cv.INTER_AREA))
    finally:
        stream.release()
    print("preview frames", count, "interval ms", stats(np.diff(times) * 1000))
    return frames


def stats(values):
    return np.percentile(values, [50, 95, 99]).round(2).tolist()


def depth(model, frame):
    image = Image.fromarray(cv.resize(frame, (518, 392))[:, :, ::-1])
    raw = np.asarray(model.predict({"image": image})["depth"])
    small = cv.resize(raw, (320, 180))
    lo, hi = np.percentile(small, [5, 95])
    return np.clip((small - lo) / max(hi - lo, 0.01), 0, 1)


def flow(a, b):
    # Reject ambiguous matches and subtract dominant screen translation.
    p = cv.goodFeaturesToTrack(a, 400, 0.006, 5)
    if p is None or len(p) < 12:
        return None
    q, ok, _ = cv.calcOpticalFlowPyrLK(a, b, p, None, winSize=(15, 15), maxLevel=2)
    back, rev, _ = cv.calcOpticalFlowPyrLK(b, a, q, None, winSize=(15, 15), maxLevel=2)
    keep = (ok * rev).ravel().astype(bool) & (
        np.linalg.norm(back - p, axis=2).ravel() < 1
    )
    p, q = p[keep, 0], q[keep, 0]
    if len(p) < 12:
        return None
    v = q - p
    residual = v - np.median(v, axis=0)
    speed = np.linalg.norm(residual, axis=1)
    moving = (speed > 1.8) & (speed < 32) & (np.linalg.norm(v, axis=1) > 1.5)
    moving &= ((q >= 0) & (q < (320, 180))).all(axis=1)
    if moving.sum() < 4:
        return None
    p, q, residual = p[moving], q[moving], residual[moving]
    neighbors = np.linalg.norm
    close = neighbors(q[:, None] - q, axis=2) < 24
    agree = neighbors(residual[:, None] - residual, axis=2) < 2.5
    support = (close & agree).sum(axis=1)
    valid = support >= 4
    if not valid.any():
        return None
    # Test whether the local patch matches better than the background prediction.
    pi = np.rint(p).astype(int)
    qi = np.rint(q).astype(int)
    bg = np.rint(q - residual).astype(int)

    def patches(image, centers):
        x, y = centers.T
        offset = np.arange(-3, 4)
        return image[
            (y[:, None, None] + offset[:, None]).clip(0, 179),
            (x[:, None, None] + offset).clip(0, 319),
        ].astype(np.float32)

    source = patches(a, pi)

    def error(centers):
        diff = source - patches(b, centers)
        return np.mean(
            np.abs(diff - diff.mean(axis=(1, 2), keepdims=True)), axis=(1, 2)
        )

    match = error(qi)
    margin = np.clip(a.mean() * 0.02, 0.4, 1.5)
    better = match + margin < error(bg) * 0.8
    verified = (close & agree & better).sum(axis=1) * better
    return p[valid].astype(int), q[valid].astype(int), support[valid], verified[valid]


def fixtures(frames, kind):
    rng = np.random.default_rng(42)
    for i in range(96):
        j = i % 12
        source = frames[(i // 12) * len(frames) // 8]
        scene = np.roll(source, 2 * j, axis=1)
        x, y = 40 + 13 * j, 25 + (i // 12 * 37) % 120
        if kind != "pan":
            # Use a textured patch from the same scene as the moving target.
            patch = source[64:104, 216:256]
            scene[y : y + 40, x : x + 40] = patch
        if kind == "dim":
            scene = scene.astype(float) * 0.27 + rng.normal(0, 1.5, scene.shape)
        else:
            scene = scene.astype(float) * (2.3 + 0.04 * (-1) ** j) + 60
            for center in rng.integers([0, 0], [320, 180], (55, 2)):
                cv.circle(scene, tuple(center), 2, (255, 255, 255), -1)
        yield np.clip(scene, 0, 255).astype(np.uint8), (x, y)


def evaluate(model, name, sequence):
    timing, changes, levels = [], [], []
    last_gray = last_d = None
    found = np.zeros(5, int)
    hits = np.zeros(5, int)
    shifts = np.zeros(4, int)
    for i, (frame, origin) in enumerate(sequence):
        t = perf_counter()
        gray = cv.cvtColor(frame, cv.COLOR_BGR2GRAY)
        points = flow(last_gray, gray) if i else None
        mid = perf_counter()
        d = depth(model, frame)
        end = perf_counter()
        if i and (name == "live" or i % 12):
            timing.append([(mid - t) * 1000, (end - mid) * 1000])
            levels.append(gray.mean())
            changes.append(np.abs(d - last_d).mean())
            if points is not None:
                p, q, score, verified = points
                near = d[q[:, 1], q[:, 0]]
                delta = np.abs(near - last_d[p[:, 1], p[:, 0]])
                scores = [
                    score,
                    score * (0.5 + near),
                    score * (delta < 0.18),
                    verified * (verified >= 3),
                    verified * (verified >= 4),
                ]
                best = [s.argmax() for s in scores]
                active = np.array([s.max() > 0 for s in scores])
                found += active
                shifts += active[1:] & (
                    np.linalg.norm(q[best[1:]] - q[best[0]], axis=1) > 24
                )
                if origin is not None:
                    pos = q[best] - origin
                    hits += active & ((pos >= 0) & (pos < 40)).all(axis=1)
        last_d, last_gray = d, gray
    ms = np.array(timing)
    print(
        name,
        len(ms),
        "luma",
        stats(levels),
        "active",
        found,
        "hits",
        hits if name in ("dim", "bright") else "-",
        "shift",
        shifts,
        "depth change",
        stats(changes),
        "flow ms",
        stats(ms[:, 0]),
        "depth ms",
        stats(ms[:, 1]),
        "combined",
        stats(ms.sum(axis=1)),
        flush=True,
    )


if __name__ == "__main__":
    cv.setNumThreads(1)
    model = ct.models.MLModel(sys.argv[1])
    frames = capture(150)
    for _ in range(5):
        depth(model, frames[0])
    evaluate(model, "live", ((frame, None) for frame in frames))
    for mode in ("pan", "bright", "dim"):
        evaluate(model, mode, fixtures(frames, mode))
