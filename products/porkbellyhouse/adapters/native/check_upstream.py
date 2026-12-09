"""Build exactly the same reader and contract tests against two upstream revisions.

Run in a developer shell with cmake, ctest and the native dependencies on PATH.
Supply --deps to use local json, hidapi, zlib and optional googletest sources.
"""
import argparse
from pathlib import Path
import subprocess
import tarfile

HERE = Path(__file__).resolve().parent
PRODUCT = HERE.parent.parent
ROOT = PRODUCT.parent.parent
HISTORY = ("039dada", "6d804cb")
INPUTS = ("apps/doorman-dongle-manager", "apps/openhouse-installer", "apps/openhouse-overlay",
          "src", "include", "cmake", "doorman/common", "tests/unit")

def run(*args):
    subprocess.run(args, cwd=ROOT, check=True)

def main():
    args = argparse.ArgumentParser()
    args.add_argument("--deps", type=lambda x: Path(x).resolve())
    options = args.parse_args()
    for rev in HISTORY:
        work = PRODUCT / "target" / "upstream-compat"
        src, build = work / rev, work / (rev + "-build")
        src.mkdir(parents=True, exist_ok=True)
        archive = work / (rev + ".tar")
        run("git", "archive", "-o", archive, rev, *INPUTS)
        with tarfile.open(archive) as tar:
            tar.extractall(src, filter="data")
        config = [f"-DPBH_UPSTREAM={src}", "-DCMAKE_BUILD_TYPE=Release", "-DBUILD_TESTING=ON"]
        if options.deps:
            config.append(f"-DPBH_DEPS={options.deps}")
        run("cmake", "-S", HERE, "-B", build, *config)
        run("cmake", "--build", build, "--config", "Release", "--clean-first", "--parallel", "4")
        run("ctest", "--test-dir", build, "-C", "Release", "--output-on-failure")

if __name__ == "__main__":
    main()
