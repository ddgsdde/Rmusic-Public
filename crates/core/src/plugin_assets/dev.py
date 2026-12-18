#!/usr/bin/env python3
"""Offline R-Music plugin scaffold, bounded RPC contract checks and packaging."""
import argparse
import json
import math
import pathlib
import re
import selectors
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile

ASSETS = pathlib.Path(__file__).resolve().parent
MAX_REPLY = 128 * 1024
ID = re.compile(r"^(?!(?:con|prn|aux|nul|com[1-9]|lpt[1-9])$)[a-z][a-z0-9_-]{0,63}$")


def validate(manifest):
    if not ID.fullmatch(manifest.get("id", "")):
        raise ValueError("invalid plugin id")
    if manifest.get("api_version") != "1" or manifest.get("entrypoint") != "provider.py":
        raise ValueError("expected API 1 and provider.py")
    if not re.fullmatch(r"\d+\.\d+\.\d+(?:-[\w.-]+)?", manifest.get("version", "")):
        raise ValueError("expected SemVer version")
    if not manifest.get("core_api"):
        raise ValueError("core_api is required")
    kind = manifest.get("kind", "source")
    if kind not in ("extension", "source"):
        raise ValueError("unsupported plugin kind")
    if "configuration_v1" in manifest:
        schema(manifest["configuration_v1"])
        if manifest["configuration_v1"]["type"] != "object":
            raise ValueError("configuration must be an object")
    if kind == "source" and ("extensions" in manifest or "extension_api" in manifest):
        raise ValueError("source cannot declare extension actions")
    if kind == "extension":
        if manifest.get("extension_api") != "1" or not 1 <= len(manifest.get("extensions", [])) <= 32:
            raise ValueError("invalid extension contract")
        methods = set()
        for method in manifest.get("extensions", []):
            name = method.get("method")
            if not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", name) or name in methods:
                raise ValueError("invalid or duplicate method")
            methods.add(name)
            if method.get("kind") not in ("metadata", "statistics", "automation"):
                raise ValueError("unknown extension kind")
            if "context" in method and method["context"] != "library_summary_v1":
                raise ValueError("unknown extension context")
            for field in ("title", "description"):
                if field in method and (not isinstance(method[field], str) or not 1 <= len(method[field].encode()) <= 500):
                    raise ValueError("invalid extension " + field)
            if method.get("scope") not in ("read", "library", "control", "admin") or method.get("effect") not in ("none", "proposal"):
                raise ValueError("invalid scope or effect")
            if method.get("scope") == "read" and method.get("effect") == "proposal":
                raise ValueError("read methods cannot propose mutations")
            for key in ("input", "output"):
                schema(method[key])


def identifiers(items, limit):
    return (isinstance(items, list) and len(items) <= limit
            and all(isinstance(i, str) and re.fullmatch(r"[a-zA-Z0-9_-]{1,64}", i) for i in items)
            and len(set(items)) == len(items))


def source_contract(manifest, report=None):
    if report is not None:
        methods = report.get("methods")
        if report.get("version") != 1 or not identifiers(methods, 128):
            raise ValueError("invalid registered RPC methods")
    bindings = json.loads((ASSETS / "source_methods.json").read_text(encoding="utf-8"))
    if manifest.get("kind") == "extension":
        caps = manifest.get("capabilities", [])
        if not identifiers(caps, 64) or any(cap in caps for cap, _ in bindings):
            raise ValueError("invalid capabilities for extension")
        if report is not None:
            names = report.get("extensions")
            if ("extension_invoke" not in methods or not identifiers(names, 32) or
                    set(names) != {entry["method"] for entry in manifest["extensions"]}):
                raise ValueError("extension registration does not match manifest")
        return
    capabilities = manifest.get("capabilities")
    if capabilities is None:
        return  # Legacy API v1 packages keep their previous contract.
    if not identifiers(capabilities, 64):
        raise ValueError("invalid or duplicate source capabilities")
    if "authentication" in manifest:
        auth = manifest["authentication"]
        if not auth or not identifiers([item.get("id") for item in auth], 16):
            raise ValueError("invalid authentication ids")
        for item in auth:
            mode = item.get("mode")
            fields = item.get("fields", [])
            if mode not in ("qr_login", "token", "credential_form", "server_password", "oauth_url"):
                raise ValueError("invalid authentication mode")
            if (not fields and mode in ("token", "credential_form", "server_password") or
                    not identifiers([f.get("id") for f in fields], 16) or
                    any(f.get("kind") not in ("text", "secret", "url") for f in fields)):
                raise ValueError("invalid authentication fields")
    options = manifest.get("quality_options", [])
    if not isinstance(options, list) or not identifiers([item.get("id") for item in options], 32):
        raise ValueError("invalid or duplicate quality ids")
    if report is not None:
        for capability, method in bindings:
            if capability in capabilities and method not in methods:
                raise ValueError(f"declared capability {capability} has no implemented method {method}")


def exercise(directory, cases_file):
    manifest = check(directory)
    raw = pathlib.Path(cases_file).read_bytes()
    if len(raw) > 128 * 1024:
        raise ValueError("scenario file exceeds 128 KiB")
    cases = json.loads(raw)
    if not isinstance(cases, list) or not 1 <= len(cases) <= 32:
        raise ValueError("expected 1..32 scenarios")
    requests = [(case["method"], case.get("params", {})) for case in cases]
    replies = rpc(directory, requests, timeout=25, allow_errors=True)
    for case, reply in zip(cases, replies):
        if "expected_error" in case:
            if reply.get("error", {}).get("code") != case["expected_error"]:
                raise ValueError("scenario error classification mismatch")
            continue
        if "error" in reply:
            raise ValueError("scenario returned an unexpected plugin error")
        expected = case.get("expected", {})
        if not isinstance(reply, dict) or any(reply.get(key) != value for key, value in expected.items()):
            raise ValueError("scenario result mismatch")
        if case["method"] in ("search", "playlist_tracks", "liked_songs", "recommendations", "album_catalog", "related_catalog"):
            for track in reply.get("items", []):
                if not track.get("id", "").startswith(manifest["id"] + ":") or track.get("source") != manifest["id"]:
                    raise ValueError("scenario returned foreign track identity")
    return manifest


def schema(value, depth=0):
    allowed = {"type", "properties", "required", "additionalProperties", "items", "maxItems",
               "minimum", "maximum", "enum", "maxLength", "description", "secret"}
    if depth > 8 or not isinstance(value, dict) or set(value) - allowed:
        raise ValueError("unsupported or deeply nested schema")
    for key in ("minimum", "maximum"):
        if key in value and (type(value[key]) not in (int, float) or not math.isfinite(value[key])):
            raise ValueError("invalid numeric bound")
    if value.get("minimum", -math.inf) > value.get("maximum", math.inf):
        raise ValueError("reversed bounds")
    if "enum" in value and (not isinstance(value["enum"], list) or not 1 <= len(value["enum"]) <= 64 or
                            any(type(item) not in (str, int, float, bool) for item in value["enum"])):
        raise ValueError("invalid enum")
    kind = value.get("type")
    if kind == "object":
        props = value.get("properties")
        required = value.get("required", [])
        if (value.get("additionalProperties") is not False or not isinstance(props, dict)
                or not identifiers(list(props), 32) or not identifiers(required, len(props))
                or not set(required).issubset(props)):
            raise ValueError("objects must be closed and bounded")
        for item in value.get("properties", {}).values():
            schema(item, depth + 1)
    elif kind == "array":
        if not 0 <= value.get("maxItems", -1) <= 1000:
            raise ValueError("arrays need maxItems <= 1000")
        schema(value["items"], depth + 1)
    elif kind == "string":
        if not 0 <= value.get("maxLength", -1) <= 8192:
            raise ValueError("strings need maxLength <= 8192")
    elif kind not in ("integer", "number", "boolean"):
        raise ValueError("unsupported schema type")


def rpc(directory, requests, timeout=8, allow_errors=False):
    """No installed credentials, bounded pipe, deadline, kill-and-wait on every exit."""
    with tempfile.TemporaryDirectory(prefix="rmusic-plugin-check-") as data:
        import os
        env = {k: v for k, v in os.environ.items()
               if not any(word in k.upper() for word in ("TOKEN", "SECRET", "PASSWORD", "API_KEY"))}
        env["RMUSIC_PROVIDER_DATA_DIR"] = data
        # Feeding a large scenario through a pipe can stall before the timeout
        # starts if a provider writes first or never reads stdin.
        with tempfile.TemporaryFile(dir=data) as payload:
            for i, (method, params) in enumerate(requests):
                line = json.dumps({"id": str(i), "method": method, "params": params}, ensure_ascii=False).encode() + b"\n"
                if len(line) > MAX_REPLY:
                    raise ValueError("RPC request exceeds 128 KiB")
                payload.write(line)
            payload.seek(0)
            process = subprocess.Popen([sys.executable, "-u", "provider.py"], cwd=directory, env=env,
                                       stdin=payload, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        selector = selectors.DefaultSelector()
        try:
            selector.register(process.stdout, selectors.EVENT_READ)
            deadline = time.monotonic() + timeout
            buffer = b""
            while time.monotonic() < deadline:
                ready = selector.select(max(0, deadline - time.monotonic()))
                if not ready:
                    raise ValueError("RPC timed out")
                chunk = process.stdout.read1(4096)
                if not chunk:
                    break
                buffer += chunk
                if len(buffer) > MAX_REPLY:
                    raise ValueError("RPC output exceeds 128 KiB")
            else:
                raise ValueError("RPC timed out")
            replies = [json.loads(line) for line in buffer.splitlines()]
            if len(replies) != len(requests):
                raise ValueError("RPC reply count mismatch")
            for i, reply in enumerate(replies):
                if reply.get("id") != str(i) or ("error" in reply and not allow_errors) or ("result" not in reply and "error" not in reply):
                    raise ValueError("RPC correlation or result failed")
            return [r["result"] if "result" in r else {"error": r["error"]} for r in replies]
        finally:
            selector.close()
            if process.poll() is None:
                process.kill()
            process.wait(timeout=3)
            process.stdout.close()


def check(directory):
    directory = pathlib.Path(directory).resolve()
    raw = (directory / "manifest.json").read_bytes()
    if len(raw) > 64 * 1024:
        raise ValueError("manifest exceeds 64 KiB")
    manifest = json.loads(raw)
    validate(manifest)
    source_contract(manifest)
    requests = [("manifest", {}), ("health", {})]
    if "contract_probe_v1" in manifest.get("capabilities", []):
        requests.append(("contract", {}))
    replies = rpc(directory, requests)
    if len(replies) > 2:
        if not isinstance(replies[2], dict):
            raise ValueError("contract result must be an object")
        source_contract(manifest, replies[2])
    if replies[0] != manifest or replies[1].get("status") != "ready":
        raise ValueError("manifest consistency or health failed")
    return manifest


def init(identifier, kind, output):
    if not ID.fullmatch(identifier):
        raise ValueError("invalid plugin id")
    directory = pathlib.Path(output)
    directory.mkdir(parents=False, exist_ok=False)
    manifest = json.loads((ASSETS / (kind + ".json")).read_text(encoding="utf-8"))
    manifest["id"] = identifier
    (directory / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    shutil.copyfile(ASSETS / (kind + ".py"), directory / "provider.py")
    shutil.copyfile(ASSETS / "sdk.py", directory / "rmusic_plugin.py")
    shutil.copyfile(ASSETS / "source_methods.json", directory / "source_methods.json")
    shutil.copyfile(ASSETS / "dev.py", directory / "plugin_dev.py")
    shutil.copyfile(ASSETS / "DEVELOPMENT.md", directory / "README.md")


def pack(directory, output):
    manifest = check(directory)
    directory = pathlib.Path(directory).resolve()
    files = []
    for path in directory.rglob("*"):
        parts = path.relative_to(directory).parts
        if any(p.startswith(".") or p in ("__pycache__", "data", "node_modules") for p in parts):
            continue
        if path.is_symlink():
            raise ValueError("package must not contain symlinks")
        if path.is_file() and path.name not in ("configuration.json", "plugin_dev.py", "source_methods.json") and path.suffix.lower() in (".py", ".json", ".md", ".txt"):
            files.append(path)
    if sum(p.stat().st_size for p in files) > 64 * 1024 * 1024:
        raise ValueError("expanded package exceeds 64 MiB")
    import os
    destination = pathlib.Path(output)
    with tempfile.NamedTemporaryFile(prefix=".rmusic-package-", suffix=".partial", dir=destination.parent) as stream:
        with zipfile.ZipFile(stream, "w", zipfile.ZIP_DEFLATED) as archive:
            for path in sorted(files):
                archive.write(path, path.relative_to(directory).as_posix())
        stream.flush()
        if stream.tell() > 16 * 1024 * 1024:
            raise ValueError("compressed package exceeds 16 MiB")
        os.fsync(stream.fileno())
        os.link(stream.name, destination)  # Publish a complete package without overwriting.
    return manifest


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    create = commands.add_parser("init")
    create.add_argument("id")
    create.add_argument("--kind", choices=("source", "extension"), default="extension")
    create.add_argument("--output", required=True)
    verify = commands.add_parser("check")
    verify.add_argument("directory")
    verify.add_argument("--scenarios", help="JSON scenarios executed with an empty data directory")
    build = commands.add_parser("pack")
    build.add_argument("directory")
    build.add_argument("--output", required=True)
    args = parser.parse_args()
    try:
        if args.command == "init":
            init(args.id, args.kind, args.output)
            print(json.dumps({"created": args.output, "kind": args.kind}))
        else:
            result = pack(args.directory, args.output) if args.command == "pack" else exercise(args.directory, args.scenarios) if args.scenarios else check(args.directory)
            checks = ["manifest", "rpc_manifest", "health"]
            if "contract_probe_v1" in result.get("capabilities", []):
                checks.append("extension_methods" if result.get("kind") == "extension" else "source_methods")
            if args.command == "check" and args.scenarios:
                checks.append("scenarios")
            print(json.dumps({"passed": True, "id": result["id"], "checks": checks}))
    except Exception as error:
        print(json.dumps({"passed": False, "error": str(error)}), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
