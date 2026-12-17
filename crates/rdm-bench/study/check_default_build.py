#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.9"
# dependencies = []
# ///
"""G1: the default build is unchanged by the profiler (R01, Part 2, Guards).

Exit code only: 0 when every check holds, 1 when one fails (each failure names its check on
stderr). Run from anywhere: `uv run crates/rdm-bench/study/check_default_build.py`.

The checks:
  1. `cargo tree -p rdm-engine -e normal` lists no `stichotrope-rs`.
  2. The same with `--features profile` lists it.
  3. `cargo tree -p stichotrope-rs -e normal` lists no dependency.
  4. Across the whole workspace, nothing depends on `stichotrope-rs` by default. Cargo unifies
     features across members, so a member that turned `rdm-engine/profile` on would leak the
     spans into `cargo test --workspace`; `-p` alone cannot see that, this check can.
  5. `rdm-engine` alone has no `delivery` feature on (the marker wait is the bench's and the tests'),
     `--features delivery` turns it on, and `rdm-bench` always builds the engine with it.
  6. `rdm-schema` follows the same rule as the engine: it lists no `stichotrope-rs` by itself, and lists
     it with `--features profile`.
  7. The `rdm-schema` that the product `rdm-engine` links is built without `profile` (a normal
     dependency on it with `profile` would put the spans in the product), and
     `rdm-engine --features profile` builds it with `profile` (the forwarding the engine's profile
     feature owes).
  8. The same for `test-support`, the visit counter of `rdm-schema/src/visits.rs`: the product
     `rdm-engine` links `rdm-schema` without it, and `rdm-engine --features test-support` builds
     it with the feature.
"""

import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]


def tree(*args: str, edges: str = "normal") -> list[str]:
    """Run `cargo tree --locked` and return its non-empty lines."""
    cmd = ["cargo", "tree", "--locked", "-e", edges, "--prefix", "none", *args]
    done = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True)
    if done.returncode != 0:
        sys.stderr.write(done.stderr)
        raise SystemExit(f"G1: `{' '.join(cmd)}` failed with exit code {done.returncode}")
    return [line for line in done.stdout.splitlines() if line.strip()]


def features_of(crate: str, *args: str) -> set[str]:
    """The features `cargo tree` says `crate` is built with, for the packages in `args`."""
    for line in tree("--format", "{p}|{f}", *args):
        package, _, features = line.partition("|")
        if package.startswith(f"{crate} "):
            return set(features.split(","))
    raise SystemExit(f"G1: no {crate} in `cargo tree {' '.join(args)}`")


def engine_features(*args: str) -> set[str]:
    return features_of("rdm-engine", *args)


def names(lines: list[str]) -> set[str]:
    return {line.split()[0] for line in lines}


def main() -> int:
    failures = []

    if "stichotrope-rs" in names(tree("-p", "rdm-engine")):
        failures.append("engine-default: `rdm-engine` lists stichotrope-rs without `profile`")
    if "stichotrope-rs" not in names(tree("-p", "rdm-engine", "--features", "profile")):
        failures.append("engine-profile: `rdm-engine --features profile` does not list stichotrope-rs")
    own = tree("-p", "stichotrope-rs")
    if len(own) != 1:
        failures.append(f"profiler-deps: stichotrope-rs lists dependencies: {sorted(names(own) - {'stichotrope-rs'})}")
    # `-i` lists the package, then whatever depends on it. In the default build that is nothing.
    dependents = tree("--workspace", "-i", "stichotrope-rs")
    if len(dependents) != 1:
        failures.append(f"workspace-leak: the default workspace build depends on stichotrope-rs: {dependents[1:]}")

    if "stichotrope-rs" in names(tree("-p", "rdm-schema")):
        failures.append("schema-default: `rdm-schema` lists stichotrope-rs without `profile`")
    if "stichotrope-rs" not in names(tree("-p", "rdm-schema", "--features", "profile")):
        failures.append("schema-profile: `rdm-schema --features profile` does not list stichotrope-rs")
    if "profile" in features_of("rdm-schema", "-p", "rdm-engine"):
        failures.append("engine-links-schema-profile: the `rdm-schema` of `rdm-engine` is built with `profile` by default")
    if "profile" not in features_of("rdm-schema", "-p", "rdm-engine", "--features", "profile"):
        failures.append("engine-forwards-profile: `rdm-engine --features profile` does not build `rdm-schema` with `profile`")

    if "test-support" in features_of("rdm-schema", "-p", "rdm-engine"):
        failures.append("engine-links-schema-test-support: the `rdm-schema` of `rdm-engine` is built with `test-support` by default")
    if "test-support" not in features_of("rdm-schema", "-p", "rdm-engine", "--features", "test-support"):
        failures.append("engine-forwards-test-support: `rdm-engine --features test-support` does not build `rdm-schema` with `test-support`")

    if "delivery" in engine_features("-p", "rdm-engine"):
        failures.append("engine-delivery-default: `rdm-engine` has `delivery` on by default")
    if "delivery" not in engine_features("-p", "rdm-engine", "--features", "delivery"):
        failures.append("engine-delivery: `rdm-engine --features delivery` does not turn it on")
    if "delivery" not in engine_features("-p", "rdm-bench"):
        failures.append("bench-delivery: `rdm-bench` builds the engine without `delivery`")

    for failure in failures:
        sys.stderr.write(f"G1 FAIL {failure}\n")
    if not failures:
        sys.stdout.write("G1 ok\n")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
