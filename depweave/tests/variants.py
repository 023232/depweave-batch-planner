"""Single-fault changes in a trusted build. Each process selects exactly one fault."""

from __future__ import annotations

from pathlib import Path


# All branches are compiled together. With the selector absent the resulting
# library is the clean reference. The candidate planner is never linked here.
SWITCH = """
fn fault(index: u8) -> bool {
    static SELECTED: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    let active = SELECTED.get_or_init(|| {
        std::env::var("DW_VARIANT").ok().and_then(|v| v.parse().ok()).unwrap_or(0)
    });
    *active == index
}
"""

# Each replacement has an explicit match count to detect fixture drift.
EDITS = {
    "build-source": (
        "link(host(dep.used), target(dep.owner));",
        "link(if fault(1) { target(dep.used) } else { host(dep.used) }, target(dep.owner));",
        1,
    ),
    "build-host": (
        "link(host(dep.used), host(dep.owner));",
        "if dep.kind != Kind::Build || !fault(2) { link(host(dep.used), host(dep.owner)); }",
        2,
    ),
    "dev-filter": (
        "dev_only: dep.kind == Kind::Dev,",
        "dev_only: dep.kind == Kind::Dev && !fault(3),",
        1,
    ),
    "owner-platform": (
        "if self.to & 1 == 0 { p.target }",
        "if self.to & 1 == 0 || fault(4) { p.target }",
        1,
    ),
    "pinned-seed": (
        "if self.pinned[u] & bit != 0 {",
        "if self.pinned[u] & bit != 0 && !fault(5) {",
        1,
    ),
    "pinned-transit": (
        "!(r.pinned[link.to] | r.reached[link.to])",
        "!((if fault(6) { 0 } else { r.pinned[link.to] }) | r.reached[link.to])",
        1,
    ),
    "lane-leak": (
        "self.reached[u] |= bit;",
        "self.reached[u] |= if fault(7) { bit | 1 } else { bit };",
        1,
    ),
    "lane-63": (
        "for &u in &s.changed {",
        "for &u in &s.changed { if slot == 63 && fault(8) { continue; }",
        1,
    ),
    "duplicate-root": (
        "r.report.affected[id].push(root);",
        "if !fault(9) || r.report.affected[id].last() != Some(&root) { r.report.affected[id].push(root); }",
        1,
    ),
    "host-root": (
        "if r.reached[target(root)] & bit != 0 {",
        "if r.reached[target(root)] & bit != 0 || (fault(10) && r.reached[host(root)] & bit != 0) {",
        1,
    ),
    "root-order": (
        "        }\n        for u in r.touched.drain(..) {",
        "            if fault(11) { r.report.affected[id].sort_unstable(); }\n"
        "        }\n        for u in r.touched.drain(..) {",
        1,
    ),
    "platform-31": (
        "s.profile.target >= 32",
        "(s.profile.target >= 32 || (fault(12) && s.profile.target == 31))",
        1,
    ),
}


def control_files(here: Path, classes: dict) -> dict[str, bytes]:
    base = here / "base" / "src"
    kernel = (base / "kernel.rs").read_bytes().decode("utf-8")
    if [name for names in classes.values() for name in names] != list(EDITS):
        raise RuntimeError("variant manifest mismatch")
    for index, (before, after, count) in enumerate(EDITS.values(), 1):
        if kernel.count(before) != count or f"fault({index})" not in after:
            raise RuntimeError("variant anchor mismatch")
        kernel = kernel.replace(before, after)
    return {
        "lib.rs": (base / "lib.rs").read_bytes(),
        "plan.rs": (here / "control.rs").read_bytes(),
        "kernel.rs": (kernel + SWITCH).encode("utf-8"),
    }
