"""Guard of the gain estimator: it recovers planted ratios, and turns red when it is wrong.

`gain_truth.run_gain_truth` draws a baseline and a redesign dataset from `simulate` with a planted ratio
and asks whether each interval of `gain_table` holds it. At this reduced count the 93% rule is noisy, so
the recovery test reads at `TOLERANT`, far below 93% and far above what a mutant reaches, as `test_truth`
does for G7. Each mutant is a plausible bug patched in process, never a hook in production code.
Owner: analysis_gain_lens.
"""

import numpy as np
import pytest

from rdm_analysis import battery, gain_table, gain_truth, load

SIMS = 12
B = 300
SEED = 20261210
TOLERANT = 0.80
SPREAD = 0.0944  # the largest upper 95% limit of the pilot's spread
RATIO = {"x6": {h: 6.0 for h in gain_truth.MIXED}}


def run(spread=SPREAD, ratios=RATIO, **shape):
    return gain_truth.run_gain_truth(SIMS, spread, SEED, B=B, ratios=ratios, **shape)


@pytest.fixture(scope="module")
def baseline():
    return run()


def test_planted_ratio_is_recovered(baseline):
    """6x on every OS: every group of cells holds it at the tolerant threshold, and nothing errored."""
    assert not baseline.errors, baseline.errors
    assert baseline.groups
    assert not baseline.failures(TOLERANT), baseline.failures(TOLERANT)


def _datasets(by_host, drop=None, seeds=(1, 2)):
    """A baseline and a redesign dataset with the planted gains; `drop` is (host, path) lost from the baseline."""
    base, redesign = gain_truth.planted_pair(by_host)
    cells = gain_table.gain_cells_expected()
    dictionaries = {"runs": load.read_dictionary(gain_truth.STUDY / "dictionary.json")}
    sets = []
    for spec, seed, rows in ((base, seeds[0], [r for r in cells if drop is None or (r["host"], r["path"]) != drop]), (redesign, seeds[1], cells)):
        sets.append(load.from_columns({"runs": gain_truth.simulate.simulate_dataset(spec, SPREAD, seed, cells=rows)["runs"]}, dictionaries))
    return sets, cells


def test_the_best_os_is_read_against_by_the_others():
    """A different gain per OS: `vs_best` is best for the 15x lab host and below for the 6x and 2x ones (their
    ratios lie under the 15x interval); a cell with no baseline is a row with a note, not a missing one."""
    (baseline, redesign), cells = _datasets(gain_truth.MIXED, drop=("mac", "conc_procs_p30_w0"))
    rows = gain_table.gain_rows(baseline, redesign, B=B, seed=SEED, expected=cells)
    smallest = min(r.nodes for r in rows if r.path == "single_node_read")
    lab = {r.host: r.vs_best for r in rows if r.path == "single_node_read" and r.nodes == smallest and r.host in gain_table.LAB_HOSTS}
    assert lab == {"mac": "best", "dlb2": "below", "bicmsi": "below"}, lab
    p30 = [r for r in rows if r.host == "mac" and r.path == "conc_procs_p30_w0"]
    assert p30 and all(np.isnan(r.ratio) and "redesign only" in r.note for r in p30)


# ---------------------------------------------------------------------------------------------
# The mutants: each must turn the known-truth run red while the baseline stays green
# ---------------------------------------------------------------------------------------------


def test_mutant_resampling_iterations_turns_it_red(monkeypatch):
    """Each run its own cluster where the runs of a dispatch share its effect: the intervals are too narrow."""
    shape = dict(spread=0.02, dispatches=9, runs_per_dispatch=3)
    def latency_failures():  # read at 0.90 on latency cells: the mutant's coverage (about 0.8) is far under it
        return [g for g in run(**shape).failures(0.90) if g.kind == "latency"]

    assert not latency_failures()
    original = battery.cluster_bootstrap
    monkeypatch.setattr(battery, "cluster_bootstrap", lambda v, c, *a, **k: original(v, np.arange(np.asarray(c).size), *a, **k))
    assert latency_failures()


def test_mutant_pairing_by_index_turns_it_red(monkeypatch):
    """Run i of the baseline paired with run i of the redesign, both ordered by value: the two draws are the same
    order statistic and the interval collapses. (The same indices on unordered independent runs stay green:
    measured at spreads 0.5 and 1.0 over 60 simulations, latency coverage 0.953 to 0.972 against 0.957 to 0.975,
    because independent values leave shared indices uncorrelated. Only an order shared by both sides bites.)"""
    assert not run().failures(TOLERANT)
    original = battery.cluster_bootstrap

    def paired(values, cluster, statistic, n, rng, **kwargs):
        ordered = np.sort(np.asarray(values))
        return original(ordered, np.arange(ordered.size), statistic, n, 0, **kwargs)

    monkeypatch.setattr(battery, "cluster_bootstrap", paired)
    assert run().failures(TOLERANT)


def test_mutant_dropped_cell_turns_it_red(monkeypatch):
    """A loader that loses every run of one cell: its interval is missing, which is a miss."""
    original = load.from_columns

    def without_cell(tables, dictionaries, **kwargs):
        runs = tables["runs"]
        keep = ~((np.asarray(runs["host"]) == "mac") & (np.asarray(runs["path"]) == "single_node_read"))
        return original({"runs": {c: np.asarray(v)[keep] for c, v in runs.items()}}, dictionaries, **kwargs)

    monkeypatch.setattr(load, "from_columns", without_cell)
    red = run()
    assert red.failures(TOLERANT)


def test_a_v1_table_reads_as_full_and_an_arm_is_picked_by_name():
    """A table under dictionary v1 (no `read_setting`) loads as every run `full`; `for_arm` keeps that arm and
    names the arms there are when asked for one that is not."""
    tables = gain_truth.simulate.simulate_dataset(gain_truth.planted_pair({"mac": 1.0})[0], SPREAD, 1, cells=gain_table.gain_cells_expected()[:6])
    v1 = load.read_dictionary(gain_truth.STUDY / "data" / "dictionary.v1.json")
    runs = {c: v for c, v in tables["runs"].items() if c in {x["name"] for x in v1["variables"]}}
    ds = load.from_columns({"runs": runs}, {"runs": v1})
    assert set(ds.runs["read_setting"]) == {"full"} and np.isnan(ds.runs["late_reads"]).all()
    assert gain_table.for_arm(ds, "full").runs["run_id"].size == ds.runs["run_id"].size
    with pytest.raises(ValueError, match="'full'"):
        gain_table.for_arm(ds, "a")


# ---------------------------------------------------------------------------------------------
# --per-stage: the probe of one leaf compares each span of the profiled cells (analysis_truth)
# ---------------------------------------------------------------------------------------------


def _sample_tables(runs=6, stage_scale=1.0, extra=None):
    """The sample's profiled latency run repeated `runs` times (a cluster each), with its span times scaled.

    `extra` names a second span, present with the same time as the sample's first one.
    """
    study = gain_truth.STUDY
    raw_runs = load._read_csv(study / "data/sample/runs.csv")
    raw_stages = load._read_csv(study / "data/sample/stages.csv")
    out_runs = {c: np.repeat(v[:1], runs) for c, v in raw_runs.items()}
    ids = np.array([f"sample-{i:04d}" for i in range(runs)])
    out_runs["run_id"], out_runs["cluster_id"] = ids, ids
    stage_rows = {c: np.repeat(v[:1], runs) for c, v in raw_stages.items()}
    stage_rows["run_id"] = ids
    for col in ("inclusive_ns", "exclusive_ns"):
        stage_rows[col] = np.array([str(int(float(v) * stage_scale)) for v in stage_rows[col]])
    if extra:
        stage_rows = {c: np.concatenate([v, np.array([extra if c == "stage" else x for x in v])]) for c, v in stage_rows.items()}
    dictionaries = {"runs": load.read_dictionary(gain_truth.STUDY / "dictionary.json"), "stages": load.read_dictionary(gain_truth.STUDY / "dictionary.stages.json")}
    return load.from_columns({"runs": out_runs, "stages": stage_rows}, dictionaries)


def test_per_stage_recovers_the_ratio_of_each_span():
    """Sample span times 210000 ns: a redesign at a quarter of the time is a 4x gain on that span; the span only
    the baseline has is a row with no ratio and its median kept, never a silent drop."""
    baseline = _sample_tables(extra="run.apply")
    redesign = _sample_tables(stage_scale=0.25)
    rows = {r.stage: r for r in gain_table.stage_gain_rows(baseline, redesign, B=200, seed=1)}
    stat = rows["load_file.stat"]
    assert stat.ratio == pytest.approx(4.0) and stat.lo == pytest.approx(4.0) and stat.hi == pytest.approx(4.0)
    assert (stat.median_baseline_ns, stat.median_redesign_ns) == (210000, 52500)
    gone = rows["run.apply"]
    assert np.isnan(gone.ratio) and gone.median_redesign_ns == 0 and "does not run there" in gone.note


def test_per_stage_on_the_sample_alone_has_too_few_clusters():
    """The committed sample is one run: a span with fewer than three clusters a side has no ratio, said so."""
    ds = load.load_dataset(gain_truth.STUDY / "manifest.json")
    (row,) = gain_table.stage_gain_rows(ds, ds, B=100, seed=0)
    assert row.stage == "load_file.stat" and np.isnan(row.ratio) and "fewer than 3 clusters" in row.note


def test_per_stage_command_writes_the_table(tmp_path, capsys):
    out = tmp_path / "stages.csv"
    manifest = gain_truth.STUDY / "manifest.json"
    assert gain_table.main(["--baseline", str(manifest), "--redesign", str(manifest), "--out", str(out), "--per-stage", "--B", "50"]) == 0
    header, *body = out.read_text().splitlines()
    assert header.split(",") == gain_table.STAGE_HEADER and len(body) == 1
    assert "1 spans, 0 with a gain" in capsys.readouterr().err
