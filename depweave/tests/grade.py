"""Standalone offline evaluator. Run in the isolated verifier environment."""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

from runtime import Runtime, put_files
from source_guard import Rejection, snapshot, test_names, validate
from variants import EDITS, control_files


PUBLIC = ["cycle_terminates", "empty_batch", "input_checked_before_execution", "release_list"]
CHECKER = ("check.rs", "oracle.rs", "cases.rs", "workloads.rs")


def initial() -> dict:
    return {
        "score": 0,
        "accepted": False,
        "blockers": [],
        "groups": {
            "modification_scope": {"points": 0, "maximum": 10},
            "conventions": {"points": 0, "maximum": 10},
            "code_quality": {"points": 0, "maximum": 60, "functional": {}, "performance": {}},
            "test_quality": {"points": 0, "maximum": 20, "detected": 0},
        },
    }


def case_result(rt: Runtime, name: str, count: int, limits: dict | None) -> dict:
    result = rt.run([rt.binary("check"), name], "group")
    if not result.ok:
        return {"status": result.status if result.status != "complete" else "incomplete"}
    text = result.text.strip()
    failure = re.fullmatch(r"FAIL (\d+) (invalid-input|unexpected-error|affected|replay) (\d+)", text)
    if failure:
        case, reason, row = failure.groups()
        detail = {"status": reason, "case": int(case)}
        if reason == "affected":
            detail["row"] = int(row)
        return detail
    if limits is None:
        if text != f"OK {count}":
            return {"status": "incomplete"}
        return {"status": "passed", "cases": count}
    found = re.fullmatch(r"OK 1 (\d+) (\d+) (\d+) (\d+)", text)
    if not found:
        return {"status": "incomplete"}
    waves, wave_limit, sends, send_limit = map(int, found.groups())
    if wave_limit != limits["waves"] or send_limit != limits["sends"]:
        raise RuntimeError("workload and rubric differ")
    passed = waves <= wave_limit and sends <= send_limit
    return {
        "status": "passed" if passed else "budget",
        "waves": waves, "wave_limit": wave_limit, "sends": sends, "send_limit": send_limit,
    }


def grade_code(rt: Runtime, cfg: dict, report: dict) -> None:
    put_files(rt.check, {name: (HERE / name).read_bytes() for name in CHECKER})
    if not rt.compile_check().ok:
        raise RuntimeError("trusted checker build")
    quality = report["groups"]["code_quality"]
    for group in ("functional", "performance"):
        for name, rule in cfg[group].items():
            count, limits = (rule, None) if group == "functional" else (1, rule)
            result = case_result(rt, name, count, limits)
            quality[group][name] = result
            if result["status"] == "passed":
                quality["points"] += cfg["weights"][group + "_group"]
            else:
                report["blockers"].append(group + ":" + name)
                if result["status"] == "timeout":
                    return


def check_suite(rt: Runtime, names: list[str], key: str, tests: dict, blockers: list) -> bool:
    if not rt.compile_suite("regression.rs", key, control=(key == "reference")).ok:
        tests[key] = "compile"
    else:
        status, failures = rt.suite(key, names)
        tests[key] = status
        if failures:
            tests[key + "_first_failure"] = failures[0]
        if status == "passed":
            return True
    blockers.append("regressions:" + key)
    return False


def grade_tests(rt: Runtime, cfg: dict, names: list[str], report: dict) -> None:
    tests = report["groups"]["test_quality"]
    blockers = report["blockers"]
    tests["count"] = len(names)
    if not check_suite(rt, names, "candidate", tests, blockers):
        return
    put_files(rt.control, control_files(HERE, cfg["variants"]))
    if not rt.compile_control().ok:
        raise RuntimeError("trusted control build")
    if not check_suite(rt, names, "reference", tests, blockers):
        return
    tests["points"] += cfg["weights"]["regressions"]
    killed = {}
    incomplete = []
    for index, label in enumerate(EDITS, 1):
        status, failed = rt.suite("reference", names, index)
        if status == "failed" and failed:
            killed[label] = failed[0]
        elif status != "passed":
            incomplete.append(label)
    tests["detected"] = len(killed)
    tests["witnesses"] = killed
    tests["survived"] = sorted(set(EDITS) - set(killed) - set(incomplete))
    if incomplete:
        tests["unscored"] = incomplete
    tests["points"] += cfg["weights"]["variant"] * len(killed)
    if len(killed) < cfg["thresholds"]["variants"]:
        blockers.append("regressions:variant-count")
    for category, labels in cfg["variants"].items():
        if len(set(labels).intersection(killed)) < cfg["thresholds"]["per_class"]:
            blockers.append("regressions:missing-" + category)


def evaluate(folder: Path, cfg: dict, report: dict) -> None:
    groups = report["groups"]
    blockers = report["blockers"]
    weights = cfg["weights"]
    try:
        data = snapshot(folder, HERE / "base", cfg)
    except Rejection as exc:
        blockers.append("scope:" + str(exc))
        return
    groups["modification_scope"]["points"] = weights["scope"]
    conventions = groups["conventions"]
    try:
        validate(data["src/plan.rs"], cfg["source_limits"], False)
        regression = validate(data["tests/regression.rs"], cfg["source_limits"], True)
    except Rejection as exc:
        blockers.append("source:" + str(exc))
        return
    conventions["points"] += weights["source"]
    try:
        names = test_names(regression, cfg["thresholds"])
    except Rejection as exc:
        names = []
        blockers.append("regressions:" + str(exc))

    # A root-owned verifier uses a traversable parent for the nobody child.
    parent = "/tmp" if sys.platform.startswith("linux") and os.geteuid() == 0 else None
    with tempfile.TemporaryDirectory(prefix="dw", dir=parent) as temp:
        rt = Runtime(Path(temp), cfg["timeouts_seconds"])
        put_files(rt.project, data)
        build = rt.build()
        if not build.ok:
            blockers.append("build:timeout" if build.status == "timeout" else "build:failed")
            return
        if not rt.compile_suite("public.rs", "public").ok:
            raise RuntimeError("public suite build")
        status, failures = rt.suite("public", PUBLIC)
        conventions["public"] = status
        if status == "passed":
            conventions["points"] += weights["build"]
        else:
            if failures:
                conventions["first_failure"] = failures[0]
            blockers.append("public:" + status)
            if status == "timeout":
                return
        grade_code(rt, cfg, report)
        if names:
            grade_tests(rt, cfg, names, report)


def finalize(report: dict, cfg: dict) -> None:
    groups = report["groups"]
    score = sum(group["points"] for group in groups.values())
    report["score"] = score
    if score < cfg["thresholds"]["score"]:
        report["blockers"].append("score:below-threshold")
    report["accepted"] = not report["blockers"]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("logdir", type=Path)
    parser.add_argument("--harbor", action="store_true")
    args = parser.parse_args()
    report = initial()
    infrastructure = False
    try:
        cfg = json.loads((HERE / "rubric.json").read_bytes())
        evaluate(args.folder.absolute(), cfg, report)
        finalize(report, cfg)
    except Exception as exc:
        # Never expose compiler streams, host paths or exception text to the report.
        report = initial()
        report["blockers"] = ["infrastructure:" + type(exc).__name__]
        infrastructure = True
    encoded = (json.dumps(report, ensure_ascii=True, sort_keys=True, separators=(",", ":")) + "\n").encode("ascii")
    try:
        args.logdir.mkdir(parents=True, exist_ok=True)
        (args.logdir / "report.json").write_bytes(encoded)
        (args.logdir / "reward.txt").write_bytes(b"1\n" if report["accepted"] else b"0\n")
    except OSError:
        return 2
    sys.stdout.buffer.write(encoded)
    if infrastructure:
        return 2
    return 0 if report["accepted"] or args.harbor else 1


if __name__ == "__main__":
    raise SystemExit(main())
