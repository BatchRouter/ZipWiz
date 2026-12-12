"""Fetch complete, pinned Qwen BF16 tensors by verified HTTPS byte ranges."""

import argparse
import hashlib
import json
import math
import random
import struct
import urllib.request
from pathlib import Path


MODEL = "Qwen/Qwen2.5-0.5B"
REVISION = "060db6499f32faf8b98477b0a26969ef7d8b9987"
REPO = f"https://huggingface.co/{MODEL}"
CHECKPOINT = f"{REPO}/resolve/{REVISION}/model.safetensors"
CHECKPOINT_LENGTH = 988097824
CHECKPOINT_SHA256 = "88c142557820ccad55bb59756bfcfcf891de9cc6202816bd346445188a0ed342"
CDN_ETAG = '"aeb713fdee2a083353a999d46771858f952744509d8af12868a1e95e9c45c7e3"'
HEADER_SHA256 = "bd808652be103f0e4e29786b9aa8829e0f38607880486926c7246ee2de577a76"
TENSORS = {
    "attention": (
        "model.layers.0.self_attn.o_proj.weight",
        "8450c5e779c06840601c0b7420769b78cd2a06293cba8fe0ea172e40411dcdab",
    ),
    "mlp": (
        "model.layers.0.mlp.gate_proj.weight",
        "6e6dd78db44916446c66f317f912975f5b9929d9b753fb58286318d50d662f22",
    ),
}
CONTROL_SEED = 2601212


def fetch_range(start, end):
    wanted = f"bytes {start}-{end}/{CHECKPOINT_LENGTH}"
    request = urllib.request.Request(CHECKPOINT, headers={
        "Range": f"bytes={start}-{end}",
        "Accept-Encoding": "identity",
    })
    with urllib.request.urlopen(request, timeout=60) as response:
        count = end - start + 1
        if (response.status != 206 or not response.url.startswith("https://")
                or response.headers.get("Content-Range") != wanted
                or response.headers.get("ETag") != CDN_ETAG
                or response.headers.get("Content-Encoding", "identity") != "identity"):
            raise ValueError(f"Expected HTTP 206 with Content-Range {wanted} and pinned ETag")
        result = response.read(count + 1)
    if len(result) != count:
        raise ValueError(f"Expected {count} bytes, got {len(result)}")
    return result


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="New directory for temporary fixtures")
    args = parser.parse_args()
    args.output.mkdir()

    length_field = fetch_range(0, 7)
    header_length, = struct.unpack("<Q", length_field)
    if not 0 < header_length <= 1_000_000:
        raise ValueError(f"Unexpected header length {header_length}")
    header_bytes = fetch_range(8, 7 + header_length)
    if sha256(header_bytes) != HEADER_SHA256:
        raise ValueError("Pinned safetensors header hash mismatch")
    header = json.loads(header_bytes)
    metadata = {
        "model": MODEL, "revision": REVISION,
        "license": "Apache-2.0", "license_url": f"{REPO}/blob/{REVISION}/LICENSE",
        "checkpoint_url": CHECKPOINT, "checkpoint_bytes": CHECKPOINT_LENGTH,
        "upstream_checkpoint_sha256": CHECKPOINT_SHA256,
        "checkpoint_sha256_scope": "Hugging Face X-Linked-ETag, full file not downloaded",
        "cdn_etag": CDN_ETAG, "safetensors_header_bytes": header_length,
        "safetensors_header_sha256": HEADER_SHA256,
        "safetensors_metadata": header.get("__metadata__"), "fixtures": {},
    }
    for suffix, (name, expected_hash) in TENSORS.items():
        tensor = header[name]
        start, stop = tensor["data_offsets"]
        size = stop - start
        absolute_start = 8 + header_length + start
        absolute_end = absolute_start + size - 1
        if (tensor["dtype"] != "BF16" or size != 2 * math.prod(tensor["shape"])
                or not 1_000_000 <= size <= 10_000_000
                or start < 0 or absolute_end >= CHECKPOINT_LENGTH):
            raise ValueError(f"Unexpected tensor metadata for {name}: {tensor}")
        data = fetch_range(absolute_start, absolute_end)
        if sha256(data) != expected_hash:
            raise ValueError(f"Pinned safetensors tensor hash mismatch for {name}")
        filename = f"qwen-{suffix}.bf16"
        (args.output / filename).write_bytes(data)
        metadata["fixtures"][filename] = {
            "tensor": name, **tensor, "bytes": size, "sha256": expected_hash,
            "http_status": 206,
            "content_range": f"bytes {absolute_start}-{absolute_end}/{CHECKPOINT_LENGTH}",
        }

    control_size = metadata["fixtures"]["qwen-attention.bf16"]["bytes"]
    control = random.Random(CONTROL_SEED).randbytes(control_size)
    control_filename = "uniform.bf16"
    (args.output / control_filename).write_bytes(control)
    metadata["fixtures"][control_filename] = {
        "generator": "Python random.Random(seed).randbytes; uniform bits, BF16 words",
        "seed": CONTROL_SEED, "bytes": control_size, "sha256": sha256(control),
    }
    (args.output / "provenance.json").write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
