#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.9"
# dependencies = []
# ///
"""Check that every cell of cells_expected.csv appears in runs.csv.

The frozen interface that the seams and the run leaves use:

    check_coverage.py --host <host> [--data <dir>] [--cells <csv>]

It will exit non-zero for any expected cell absent, any exclusion without a reason, and any
kept row whose load average is at or above the host's gate. Owner: bench_cells.
Until that leaf fills it in, it always exits non-zero.
"""

import argparse
import sys
from pathlib import Path

STUDY = Path(__file__).resolve().parent


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--host", required=True, help="a host name used by cells_expected.csv")
    parser.add_argument("--data", type=Path, default=STUDY / "data" / "sample", help="directory holding runs.csv")
    parser.add_argument("--cells", type=Path, default=STUDY / "cells_expected.csv", help="the expected cells")
    parser.parse_args(argv)
    sys.stderr.write("not implemented: bench_cells\n")
    return 1


if __name__ == "__main__":
    sys.exit(main())
