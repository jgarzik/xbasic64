#!/usr/bin/env python3
"""Build release archives (.tar.gz), Debian (.deb), and RPM (.rpm) packages for xbasic64."""

from __future__ import annotations

import argparse
import hashlib
import os
import platform
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

PACKAGE_NAME = "xbasic64"
SUMMARY = "Native BASIC compiler (x86-64, aarch64) targeting 1980s-era BASIC dialects"
DESCRIPTION = (
    "xbasic64 compiles GW-BASIC, QuickBASIC, and Tandy Color BASIC programs to "
    "native machine code using Cranelift, either as standalone executables or "
    "in memory via `xbasic64 run`."
)
HOMEPAGE = "https://github.com/jgarzik/xbasic64"
MAINTAINER = "Jeff Garzik <jgarzik@pobox.com>"
LICENSE_SPDX = "MIT"

SEMVER_RE = re.compile(r"^v?(\d+\.\d+\.\d+)(?:-([0-9A-Za-z.-]+))?$")

ARCH_MAP = {
    "x86_64": ("x86_64", "amd64", "x86_64"),
    "amd64": ("x86_64", "amd64", "x86_64"),
    "aarch64": ("aarch64", "arm64", "aarch64"),
    "arm64": ("aarch64", "arm64", "aarch64"),
}


def parse_version(raw: str) -> tuple[str, str, str, str]:
    """Return (clean_ver, deb_ver, rpm_ver, rpm_rel) from a SemVer tag/version."""
    m = SEMVER_RE.match(raw.strip())
    if not m:
        raise ValueError(
            f"invalid version {raw!r}: expected SemVer like '1.2.0' or 'v1.2.0-rc.1'"
        )
    base, pre = m.group(1), m.group(2)
    if pre:
        clean = f"{base}-{pre}"
        # Debian sorts `~` before release; RPM uses 0.<pre> in Release.
        deb_ver = f"{base}~{pre.replace('-', '.')}-1"
        rpm_ver = base
        rpm_rel = f"0.1.{re.sub(r'[^0-9A-Za-z.]', '.', pre)}"
    else:
        clean = base
        deb_ver = f"{base}-1"
        rpm_ver = base
        rpm_rel = "1"
    return clean, deb_ver, rpm_ver, rpm_rel


def build_tarball(
    binary: Path,
    readme: Path,
    langref: Path,
    license_file: Path,
    out_dir: Path,
    clean_ver: str,
    tar_arch: str,
) -> Path:
    stem = f"{PACKAGE_NAME}-{clean_ver}-linux-{tar_arch}"
    out_path = out_dir / f"{stem}.tar.gz"
    with tarfile.open(out_path, "w:gz") as tf:
        for src, rel, mode in [
            (binary, f"{stem}/{PACKAGE_NAME}", 0o755),
            (readme, f"{stem}/README.md", 0o644),
            (langref, f"{stem}/LANGREF.md", 0o644),
            (license_file, f"{stem}/LICENSE", 0o644),
        ]:
            info = tf.gettarinfo(src, arcname=rel)
            info.uid = 0
            info.gid = 0
            info.uname = "root"
            info.gname = "root"
            info.mode = mode
            with src.open("rb") as f:
                tf.addfile(info, f)
    return out_path


def build_deb(
    binary: Path,
    readme: Path,
    langref: Path,
    license_file: Path,
    out_dir: Path,
    deb_ver: str,
    deb_arch: str,
) -> Path:
    out_path = out_dir / f"{PACKAGE_NAME}_{deb_ver}_{deb_arch}.deb"
    with tempfile.TemporaryDirectory(prefix="xbasic64-deb-") as tmp:
        root = Path(tmp) / "pkg"
        bin_dir = root / "usr/bin"
        doc_dir = root / f"usr/share/doc/{PACKAGE_NAME}"
        debian_dir = root / "DEBIAN"
        bin_dir.mkdir(parents=True)
        doc_dir.mkdir(parents=True)
        debian_dir.mkdir(parents=True)

        dst_bin = bin_dir / PACKAGE_NAME
        shutil.copy2(binary, dst_bin)
        os.chmod(dst_bin, 0o755)
        for src, dst_name in [
            (readme, "README.md"),
            (langref, "LANGREF.md"),
            (license_file, "copyright"),
        ]:
            dst = doc_dir / dst_name
            shutil.copy2(src, dst)
            os.chmod(dst, 0o644)

        installed_bytes = sum(
            p.stat().st_size for p in root.rglob("*") if p.is_file()
        )
        installed_kib = max(1, installed_bytes // 1024)
        control = (
            f"Package: {PACKAGE_NAME}\n"
            f"Version: {deb_ver}\n"
            f"Section: devel\n"
            f"Priority: optional\n"
            f"Architecture: {deb_arch}\n"
            f"Installed-Size: {installed_kib}\n"
            f"Depends: libc6 (>= 2.34), libgcc-s1\n"
            f"Recommends: gcc, libc6-dev\n"
            f"Maintainer: {MAINTAINER}\n"
            f"Homepage: {HOMEPAGE}\n"
            f"Description: {SUMMARY}\n"
            f" {DESCRIPTION}\n"
        )
        (debian_dir / "control").write_text(control, encoding="utf-8")
        os.chmod(debian_dir / "control", 0o644)

        subprocess.run(
            ["dpkg-deb", "--root-owner-group", "--build", str(root), str(out_path)],
            check=True,
        )
    return out_path


def build_rpm(
    binary: Path,
    readme: Path,
    langref: Path,
    license_file: Path,
    out_dir: Path,
    rpm_ver: str,
    rpm_rel: str,
    rpm_arch: str,
) -> Path:
    with tempfile.TemporaryDirectory(prefix="xbasic64-rpm-") as tmp:
        topdir = Path(tmp) / "rpmbuild"
        for sub in ("BUILD", "BUILDROOT", "RPMS", "SOURCES", "SPECS", "SRPMS"):
            (topdir / sub).mkdir(parents=True)

        sources = topdir / "SOURCES"
        shutil.copy2(binary, sources / PACKAGE_NAME)
        os.chmod(sources / PACKAGE_NAME, 0o755)
        shutil.copy2(readme, sources / "README.md")
        shutil.copy2(langref, sources / "LANGREF.md")
        shutil.copy2(license_file, sources / "LICENSE")

        spec = f"""%define debug_package %{{nil}}
%global _build_id_links none
%global __brp_strip %{{nil}}
%global __brp_strip_comment_note %{{nil}}
%global __brp_strip_static_archive %{{nil}}

Name:           {PACKAGE_NAME}
Version:        {rpm_ver}
Release:        {rpm_rel}
Summary:        {SUMMARY}
License:        {LICENSE_SPDX}
URL:            {HOMEPAGE}
ExclusiveArch:  {rpm_arch}
AutoReqProv:    yes
Recommends:     gcc
Recommends:     glibc-devel

%description
{DESCRIPTION}

%install
install -D -m 0755 %{{_sourcedir}}/{PACKAGE_NAME} %{{buildroot}}%{{_bindir}}/{PACKAGE_NAME}
install -D -m 0644 %{{_sourcedir}}/README.md %{{buildroot}}%{{_datadir}}/doc/{PACKAGE_NAME}/README.md
install -D -m 0644 %{{_sourcedir}}/LANGREF.md %{{buildroot}}%{{_datadir}}/doc/{PACKAGE_NAME}/LANGREF.md
install -D -m 0644 %{{_sourcedir}}/LICENSE %{{buildroot}}%{{_datadir}}/licenses/{PACKAGE_NAME}/LICENSE

%files
%{{_bindir}}/{PACKAGE_NAME}
%doc %{{_datadir}}/doc/{PACKAGE_NAME}/README.md
%doc %{{_datadir}}/doc/{PACKAGE_NAME}/LANGREF.md
%license %{{_datadir}}/licenses/{PACKAGE_NAME}/LICENSE
"""
        spec_path = topdir / "SPECS" / f"{PACKAGE_NAME}.spec"
        spec_path.write_text(spec, encoding="utf-8")

        subprocess.run(
            [
                "rpmbuild",
                "--define",
                f"_topdir {topdir}",
                "--target",
                rpm_arch,
                "-bb",
                str(spec_path),
            ],
            check=True,
        )

        rpms = sorted((topdir / "RPMS").rglob("*.rpm"))
        if len(rpms) != 1:
            raise RuntimeError(f"expected 1 built RPM, found {rpms}")
        out_path = out_dir / rpms[0].name
        shutil.copy2(rpms[0], out_path)
    return out_path


def write_sha256sums(artifacts: list[Path], out_dir: Path) -> Path:
    lines: list[str] = []
    for path in sorted(artifacts, key=lambda p: p.name):
        h = hashlib.sha256()
        with path.open("rb") as f:
            for chunk in iter(lambda: f.read(1024 * 1024), b""):
                h.update(chunk)
        lines.append(f"{h.hexdigest()}  {path.name}\n")
    sums_path = out_dir / "SHA256SUMS"
    sums_path.write_text("".join(lines), encoding="utf-8")
    return sums_path


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True, help="Release SemVer (e.g. v1.2.0)")
    parser.add_argument(
        "--binary", type=Path, required=True, help="Path to compiled xbasic64 binary"
    )
    parser.add_argument("--out-dir", type=Path, required=True, help="Output directory")
    parser.add_argument(
        "--arch",
        default=platform.machine(),
        help="Target Linux architecture (x86_64/amd64 or aarch64/arm64)",
    )
    parser.add_argument(
        "--readme", type=Path, default=Path("README.md"), help="Path to README.md"
    )
    parser.add_argument(
        "--langref", type=Path, default=Path("LANGREF.md"), help="Path to LANGREF.md"
    )
    parser.add_argument(
        "--license", type=Path, default=Path("LICENSE"), help="Path to LICENSE"
    )
    parser.add_argument(
        "--formats",
        default="tar,deb,rpm",
        help="Comma-separated formats to build (subset of tar,deb,rpm)",
    )
    args = parser.parse_args()

    arch_key = args.arch.lower()
    if arch_key not in ARCH_MAP:
        raise SystemExit(f"unsupported arch {args.arch!r}: expected x86_64 or aarch64")
    tar_arch, deb_arch, rpm_arch = ARCH_MAP[arch_key]

    binary = args.binary.resolve()
    readme = args.readme.resolve()
    langref = args.langref.resolve()
    license_file = args.license.resolve()
    for p in (binary, readme, langref, license_file):
        if not p.is_file():
            raise SystemExit(f"missing required input file: {p}")
    mode = binary.stat().st_mode
    if not (mode & stat.S_IXUSR):
        raise SystemExit(f"binary is not executable: {binary}")

    clean_ver, deb_ver, rpm_ver, rpm_rel = parse_version(args.version)
    args.out_dir.mkdir(parents=True, exist_ok=True)
    out_dir = args.out_dir.resolve()

    formats = [f.strip() for f in args.formats.split(",") if f.strip()]
    unknown = sorted(set(formats) - {"tar", "deb", "rpm"})
    if unknown:
        raise SystemExit(f"unknown format(s): {', '.join(unknown)}")

    built: list[Path] = []
    if "tar" in formats:
        built.append(
            build_tarball(
                binary, readme, langref, license_file, out_dir, clean_ver, tar_arch
            )
        )
    if "deb" in formats:
        built.append(
            build_deb(binary, readme, langref, license_file, out_dir, deb_ver, deb_arch)
        )
    if "rpm" in formats:
        built.append(
            build_rpm(
                binary,
                readme,
                langref,
                license_file,
                out_dir,
                rpm_ver,
                rpm_rel,
                rpm_arch,
            )
        )
    sums = write_sha256sums(built, out_dir)

    for p in [*built, sums]:
        print(f"built: {p}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
