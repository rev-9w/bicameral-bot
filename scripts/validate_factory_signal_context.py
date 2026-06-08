#!/usr/bin/env python3
"""Validate factory attestation signal-context freshness for the current PR."""

from __future__ import annotations

import os
import subprocess
import sys
from pathlib import Path

REQUIRED_CONTEXT = [
    "playbooks/devin-bicameral-factory-run.md",
    "blueprints/factory-run-signals/artifact-boundary.md",
    "blueprints/factory-run-signals/domain-entity-candidates.md",
    "blueprints/factory-run-signals/factory-learning-signals.md",
    "blueprints/factory-run-signals/minimum-product-validation.md",
]

# Documentation / governance / meta paths that do not exercise the Bicameral
# product surface and therefore do not require a product factory attestation.
# This is fail-closed: a PR is exempt only if EVERY changed path is exempt, so
# any product change (protocol/, crates/, src/, Cargo.*, dashboard/, …) still
# requires the attestation.
EXEMPT_PREFIXES = ("docs/", ".github/", "scripts/")
EXEMPT_EXACT = {
    ".gitignore",
    ".pre-commit-config.yaml",
    "LICENSE",
    "LICENSE-APACHE",
    "LICENSE-MIT",
    "NOTICE",
}


def is_exempt_path(path: str) -> bool:
    if path.endswith(".md"):
        return True
    if path in EXEMPT_EXACT:
        return True
    return any(path.startswith(prefix) for prefix in EXEMPT_PREFIXES)


def changed_files() -> list[str]:
    base_ref = os.environ.get("GITHUB_BASE_REF", "main")
    result = subprocess.run(
        ["git", "diff", "--name-only", "--diff-filter=ACMRT", f"origin/{base_ref}...HEAD"],
        check=False,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
    )
    if result.returncode != 0:
        result = subprocess.run(
            ["git", "diff", "--name-only", "--diff-filter=ACMRT", "HEAD~1...HEAD"],
            check=False,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
        )
    return [line.strip() for line in result.stdout.splitlines() if line.strip()]


def main() -> int:
    changed = changed_files()
    if changed and all(is_exempt_path(path) for path in changed):
        print(
            "Factory attestation not required: this PR changes only "
            "documentation/governance/meta paths (no product surface)."
        )
        for path in changed:
            print(f"  exempt: {path}")
        return 0

    base_command = [
        sys.executable,
        "scripts/validate-factory-attestation.py",
        ".bicameral/factory-attestations",
    ]
    base_result = subprocess.run(base_command, check=False)
    if base_result.returncode != 0:
        return base_result.returncode

    changed_attestations = changed_attestation_paths()
    if not changed_attestations:
        print_failure(
            "No changed factory attestation was found in this PR. "
            "Regenerate the commit-grounded attestation for this factory run."
        )
        return 1

    failed = False
    for attestation_path in changed_attestations:
        command = [
            sys.executable,
            "scripts/validate-factory-attestation.py",
            str(attestation_path),
        ]
        for context_path in REQUIRED_CONTEXT:
            command.extend(["--require-context", context_path])

        result = subprocess.run(command, check=False)
        if result.returncode != 0:
            failed = True

    if not failed:
        return 0

    print_failure(
        "At least one changed factory attestation does not declare the current "
        "required factory signal contracts."
    )
    return 1


def changed_attestation_paths() -> list[Path]:
    # Kept as an escape hatch for local runs or future workflow wrappers.
    env_path = os.environ.get("FACTORY_ATTESTATION_PATH")
    if env_path:
        return [Path(env_path)]

    base_ref = os.environ.get("GITHUB_BASE_REF", "main")
    result = subprocess.run(
        ["git", "diff", "--name-only", "--diff-filter=ACMRT", f"origin/{base_ref}...HEAD"],
        check=False,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
    )
    if result.returncode != 0:
        result = subprocess.run(
            ["git", "diff", "--name-only", "--diff-filter=ACMRT", "HEAD~1...HEAD"],
            check=False,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
        )

    paths = []
    for line in result.stdout.splitlines():
        path = Path(line.strip())
        if (
            len(path.parts) == 3
            and path.parts[0] == ".bicameral"
            and path.parts[1] == "factory-attestations"
            and path.suffix == ".json"
            and path.is_file()
        ):
            paths.append(path)
    return paths


def print_failure(reason: str) -> None:
    print(
        f"\nFactory signal context check failed.\n"
        "\n"
        f"{reason}\n"
        "\n"
        "This usually means the PR was created with stale factory context or the "
        "attestation was not regenerated after the factory signal rules changed.\n"
        "\n"
        "To fix:\n"
        "1. Update your local bicameral-factory checkout:\n"
        "   git -C <path-to-bicameral-factory> switch main\n"
        "   git -C <path-to-bicameral-factory> pull --ff-only\n"
        "\n"
        "2. Reinstall copied factory skills:\n"
        "   npx skills@latest add git@github.com:BicameralAI/bicameral-factory.git --copy\n"
        "\n"
        "3. Re-run the factory playbook or pre-PR attestation step.\n"
        "\n"
        "4. Regenerate .bicameral/factory-attestations/<factory_commit>.json so "
        "loaded_context includes:\n"
        + "".join(f"   - {context_path}\n" for context_path in REQUIRED_CONTEXT),
        file=sys.stderr,
    )


if __name__ == "__main__":
    raise SystemExit(main())
