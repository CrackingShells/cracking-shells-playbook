"""The loader reads the write path's four baseline datasets, and its rate check holds each to its own definition.

v1 (`baseline/`, harness e6b4f0659015) has no window row; v2 (`baseline_v2/`, harness eb65fd1079a6) rates a window by its
nominal length, which is `window_ns` less the stage row `harness.window_overrun`. The data are the real files, read in place;
the mutants change a column in memory. Owner: baseline_close."""

import json
from pathlib import Path

import numpy as np
import pytest

from rdm_analysis import load

DATA = Path(__file__).resolve().parents[2] / "study" / "data" / "write_path"
DATASETS = [f"{version}/{host}" for version in ("baseline", "baseline_v2") for host in ("mac", "dlb2")]
KEPT = {"baseline/mac": 432, "baseline/dlb2": 432, "baseline_v2/mac": 36, "baseline_v2/dlb2": 36}  # the rest of the 441 of v1 are its excluded rows


def tables_of(name):
    """The runs and stages tables of a dataset, as the loader reads them, and the dictionaries of its manifest."""
    manifest = DATA / name / "manifest.json"
    declared = {d["id"]: d for d in json.loads(manifest.read_text())["datasets"]}
    tables = {role: load._read_csv(DATA / name / declared[role]["path"]) for role in ("runs", "stages")}
    return tables, {role: load.read_dictionary(DATA / name / declared[role]["dictionary"]) for role in tables}


@pytest.mark.parametrize("name", DATASETS)
def test_every_baseline_dataset_loads(name):
    ds = load.load_dataset(DATA / name / "manifest.json")
    assert ds.runs["run_id"].size == KEPT[name]


@pytest.mark.parametrize("name", [n for n in DATASETS if n.startswith("baseline_v2")])
def test_a_wrong_rate_in_a_window_row_of_v2_is_refused(name):
    tables, dictionaries = tables_of(name)
    rates = np.array(tables["runs"]["reads_per_s"], dtype=object)
    first = next(i for i, v in enumerate(rates) if v != "NA")
    rates[first] = str(float(rates[first]) * 1.01)
    with pytest.raises(ValueError, match="reads_per_s differs"):
        load.from_columns({**tables, "runs": {**tables["runs"], "reads_per_s": rates}}, dictionaries)


@pytest.mark.parametrize("name", [n for n in DATASETS if n.startswith("baseline_v2")])
def test_without_a_window_overrun_row_the_rate_is_over_window_ns(name):
    """The rule of a harness with no `harness.window_overrun`: drop the stage table and put the nominal length in window_ns,
    so the same real rates must load, and a rate off by 1 % must not."""
    tables, dictionaries = tables_of(name)
    runs, stages = tables["runs"], tables["stages"]
    over = {r: float(ns) for r, s, ns in zip(stages["run_id"], stages["stage"], stages["exclusive_ns"]) if s == "harness.window_overrun"}
    window = np.array([("NA" if w == "NA" else str(float(w) - over[r])) for r, w in zip(runs["run_id"], runs["window_ns"])], dtype=object)
    plain = {"runs": {**runs, "window_ns": window}}
    load.from_columns(plain, {"runs": dictionaries["runs"]})
    rates = np.array(runs["reads_per_s"], dtype=object)
    first = next(i for i, v in enumerate(rates) if v != "NA")
    rates[first] = str(float(rates[first]) * 1.01)
    with pytest.raises(ValueError, match="reads_per_s differs"):
        load.from_columns({"runs": {**plain["runs"], "reads_per_s": rates}}, {"runs": dictionaries["runs"]})
