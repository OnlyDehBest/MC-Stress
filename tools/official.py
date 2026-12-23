#!/usr/bin/env python3
import hashlib
import json
import shutil
import subprocess
import sys
import tempfile
import urllib.request
import zipfile
from pathlib import Path

MANIFEST = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json"


def fetch(url):
    request = urllib.request.Request(url, headers={"User-Agent": "protocol-generator/1.0"})
    with urllib.request.urlopen(request, timeout=300) as response:
        return response.read()


def build(version, urls, target, java):
    server = json.loads(fetch(urls[version]))["downloads"]["server"]
    data = fetch(server["url"])
    if hashlib.sha1(data).hexdigest() != server["sha1"]:
        sys.exit(f"checksum mismatch for {version}")
    with tempfile.TemporaryDirectory() as work:
        work = Path(work)
        jar = work / "server.jar"
        jar.write_bytes(data)
        subprocess.run([java, "-DbundlerMainClass=net.minecraft.data.Main", "-jar", str(jar), "--reports"],
                       cwd=work, check=True, stdout=subprocess.DEVNULL)
        with zipfile.ZipFile(jar) as bundle:
            members = [n for n in bundle.namelist()
                       if n.startswith(("META-INF/versions/", "META-INF/libraries/")) and n.endswith(".jar")]
            bundle.extractall(work / "unbundled", members)
        classpath = ":".join(str(p) for p in (work / "unbundled").rglob("*.jar"))
        out = target / version
        out.mkdir(parents=True, exist_ok=True)
        shutil.copy(work / "generated" / "reports" / "packets.json", out / "packets.json")
        source = Path(__file__).resolve().parent / "Dump.java"
        subprocess.run([java, "-cp", classpath, str(source), str((out / "dump.txt").resolve())],
                       cwd=work, check=True, stdout=subprocess.DEVNULL)
    print(f"wrote {target / version}")


def main():
    if len(sys.argv) < 3:
        sys.exit("usage: tools/official.py <output directory> <version>... (JAVA_HOME must be Java 25+)")
    import os
    java = str(Path(os.environ["JAVA_HOME"]) / "bin" / "java") if "JAVA_HOME" in os.environ else "java"
    target = Path(sys.argv[1]).resolve()
    urls = {v["id"]: v["url"] for v in json.loads(fetch(MANIFEST))["versions"]}
    for version in sys.argv[2:]:
        build(version, urls, target, java)


if __name__ == "__main__":
    main()
