#!/usr/bin/env python3
"""Verify Freefall Android release APK identity and signing certificate."""

import re
import subprocess
import sys

APP_ID = "io.github.colonelpanic8.freefall"


def verify(apksigner: str, aapt: str, version: str, code: str, certificate: str, apk: str) -> None:
    signatures = subprocess.check_output(
        [apksigner, "verify", "--verbose", "--print-certs", apk], text=True
    )
    certificates = re.findall(r"certificate SHA-256 digest: ([0-9a-fA-F]+)", signatures)
    if [value.lower() for value in certificates] != [certificate.lower()]:
        raise ValueError(f"{apk}: signer must match the configured release keystore alias")
    badging = subprocess.check_output([aapt, "dump", "badging", apk], text=True)
    package = re.search(r"^package: (.+)$", badging, re.MULTILINE)
    attributes = dict(re.findall(r"(\w+)='([^']*)'", package[1])) if package else {}
    expected = {"name": APP_ID, "versionCode": code, "versionName": version}
    for key, value in expected.items():
        if attributes.get(key) != value:
            raise ValueError(f"{apk}: {key} is {attributes.get(key)!r}, expected {value!r}")
    print(f"Verified {apk}: {version} ({code}), certificate SHA-256 {certificate}")


if __name__ == "__main__":
    if len(sys.argv) != 7:
        sys.exit("Usage: verify-release-apk.py APKSIGNER AAPT VERSION CODE CERTIFICATE APK")
    try:
        verify(*sys.argv[1:7])
    except (ValueError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
