"""Convert the built OCI directory through Hostable's real TLS pull path."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path("tests").resolve()))
from oci_fixture import Registry

layout = Path(sys.argv[1])
out = Path(sys.argv[2]).resolve()


def read_blob(digest):
    algorithm, hex_id = digest.split(":")
    assert algorithm == "sha256" and len(hex_id) == 64 and hex_id.isalnum()
    return (layout / "blobs" / algorithm / hex_id).read_bytes()


with tempfile.TemporaryDirectory() as tmp:
    reg = Registry(Path(tmp) / "registry")
    try:
        desc, = json.loads((layout / "index.json").read_text())["manifests"]
        digest = desc["digest"]
        manifest = read_blob(digest)
        meta = json.loads(manifest)
        cfg = meta["config"]["digest"]
        config = json.loads(read_blob(cfg))
        assert (config["architecture"], config["os"]) == ("amd64", "linux")
        assert config["config"].get("User", "") in ("", "root", "0")
        assert config["config"]["Entrypoint"] == ["/usr/local/bin/omada-start"]
        reg.tags["test"] = digest
        reg.manifests[digest] = manifest
        reg.blobs[cfg] = read_blob(cfg)
        for layer in meta["layers"]:
            assert layer["mediaType"].endswith("gzip")
            reg.blobs[layer["digest"]] = read_blob(layer["digest"])
        print("Source manifest", digest, flush=True)
        subprocess.run(["./hostable", "pull-docker", "--image", reg.repository + ":test", "--out", str(out)],
                       env=dict(os.environ, HOSTABLE_OCI_CA_CERT=str(reg.ca)), check=True)
    finally:
        reg.close()
