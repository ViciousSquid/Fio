"""Check the float model `fio-geometry/src/kernel.rs` uses for NumPy's `@`.

    python fio-rs/diff/python/blas_dot_model.py

``engine/brush_geometry.py`` computes its windings with ``a @ b`` (1-D . 1-D:
OpenBLAS ``ddot``) and ``verts @ n`` ((m, 3) . (3,): OpenBLAS ``dgemv``). On
an x86-64 machine with FMA those kernels fuse the multiply-adds, so the
result is not the plain ``a0*b0 + a1*b1 + a2*b2``. This script states the
two forms the Rust kernel reproduces (``dot_ddot``, ``dot_gemv_row``) and
counts, over random inputs, how often each disagrees with NumPy: both counts
must be 0 on the machine the trace fixtures are generated on. (The forms are
a property of the BLAS build and CPU; on a machine without FMA, or with a
different BLAS, NumPy itself gives different last bits.)
"""
import math

import numpy as np

fma = math.fma


def dot_ddot(a, b):
    return fma(a[2], b[2], fma(a[1], b[1], a[0] * b[0]))


def dot_gemv_row(row, n, m):
    if m < 2:
        return dot_ddot(row, n)
    return fma(row[2], n[2], fma(row[0], n[0], row[1] * n[1]))


def main():
    rng = np.random.default_rng(7)
    bad_dot = bad_gemv = total_dot = total_gemv = 0
    for m in list(range(1, 20)) + [32, 33, 64]:
        for _ in range(2000):
            verts = rng.normal(size=(m, 3)) * 1000.0
            n = rng.normal(size=3)
            got = (verts @ n).tolist()
            rows, nl = verts.tolist(), n.tolist()
            for j in range(m):
                total_gemv += 1
                bad_gemv += dot_gemv_row(rows[j], nl, m) != got[j]
            total_dot += 1
            bad_dot += dot_ddot(rows[0], nl) != float(verts[0] @ n)
    print("ddot: %d of %d differ" % (bad_dot, total_dot))
    print("gemv: %d of %d differ" % (bad_gemv, total_gemv))
    return 1 if bad_dot or bad_gemv else 0


if __name__ == '__main__':
    raise SystemExit(main())
