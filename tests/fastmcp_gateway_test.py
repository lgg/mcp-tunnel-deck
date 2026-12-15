"""Isolated real FastMCP HTTP test; no user account or existing gateway touched."""
import asyncio
import base64
import hashlib
import os
import socket
import site
import subprocess
import sys
import tempfile
import time
from pathlib import Path

PACKAGE_DIR = os.environ.get("TD_TEST_PACKAGE_DIR")
if PACKAGE_DIR:
    site.addsitedir(PACKAGE_DIR)

from fastmcp import Client, FastMCP
from fastmcp.client.transports import StreamableHttpTransport
from fastmcp.server.auth import StaticTokenVerifier
from mcp.types import BlobResourceContents, ResourceLink, ToolAnnotations
from fastmcp.tools import ToolResult

ROOT = Path(__file__).resolve().parents[1]
PYTHON = [sys.executable, "-B"]
if PACKAGE_DIR:
    PYTHON += ["-I", "-c", "import site,sys,runpy; site.addsitedir(sys.argv.pop(1)); runpy.run_path(sys.argv.pop(1),run_name='__main__')", PACKAGE_DIR]
UP = "fixture-upstream-token-123"
INGRESS = "fixture-ingress-token-123"
READ = ToolAnnotations(readOnlyHint=True, destructiveHint=False)


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def fixture(port, label):
    server = FastMCP(
        "Fixture", auth=StaticTokenVerifier(tokens={UP: {"client_id": "fixture", "scopes": []}})
    )

    @server.tool(annotations=READ, meta={"openai/fileParams": ["file"]})
    def echo(text: str) -> str:
        """Echo text with the source identity."""
        return label + ":" + text

    artifact = (label.encode("ascii") * (1024 * 1024))

    @server.resource("mcp-file://fixture/artifact.bin", mime_type="application/octet-stream")
    def artifact_resource() -> bytes:
        return artifact

    @server.resource("mcp-file://fixture/unreviewed.bin")
    def unreviewed_resource() -> str:
        return "must never be exposed"

    @server.tool(annotations=READ)
    def export_file() -> ToolResult:
        return ToolResult(content=[ResourceLink(
            uri="mcp-file://fixture/artifact.bin", name="artifact.bin",
            mimeType="application/octet-stream", size=len(artifact)
        )], structured_content={"sha256": hashlib.sha256(artifact).hexdigest(),
                                "uri": "mcp-file://fixture/artifact.bin"})

    @server.tool(annotations=READ)
    def hidden() -> str:
        return "must never be exposed"

    @server.tool(annotations=ToolAnnotations(readOnlyHint=False, destructiveHint=True))
    def write() -> str:
        return "write was invoked"

    server.run(transport="http", host="127.0.0.1", port=port, path="/mcp", show_banner=False, stateless_http=True, json_response=True, log_level="WARNING")


def config(port, ports):
    body = f"""[proxy]
separator = "__"
[proxy.listen]
host = "127.0.0.1"
port = {port}
[[auth.scoped_tokens]]
token = "${{TUNNELDECK_ROUTER_INGRESS_TOKEN}}"
allow_tools = ["a__echo", "a__write", "a__export_file", "b__echo", "b__export_file"]
"""
    for name, p in zip(("a", "b"), ports):
        tools = '["echo", "write", "export_file"]' if name == "a" else '["echo", "export_file"]'
        body += f"""
[[backends]]
name = "{name}"
url = "http://127.0.0.1:{p}/mcp"
bearer_token = "${{TUNNELDECK_ROUTER_{name.upper()}_TOKEN}}"
expose_tools = {tools}
read_only_only = true
"""
    return body


async def wait(port, auth, path):
    for _ in range(80):
        try:
            async with Client(StreamableHttpTransport(
                f"http://127.0.0.1:{port}{path}", headers={"Authorization": "Bearer " + auth}
            )) as client:
                await client.list_tools()
                return
        except Exception as exc:
            last = exc; await asyncio.sleep(.2)
    raise RuntimeError("Fixture startup timed out") from last


async def test():
    ports = [free_port(), free_port()]
    port = free_port()
    processes = []
    with tempfile.TemporaryDirectory() as temp:
        file = Path(temp) / "config.toml"
        file.write_text(config(port, ports), encoding="utf-8")
        env = dict(os.environ, TUNNELDECK_ROUTER_INGRESS_TOKEN=INGRESS,
                   TUNNELDECK_ROUTER_A_TOKEN=UP, TUNNELDECK_ROUTER_B_TOKEN=UP)
        try:
            for label, p in zip(("a", "b"), ports):
                processes.append(subprocess.Popen(
                    PYTHON + [__file__, "fixture", str(p), label],
                    stdout=subprocess.DEVNULL, stderr=None
                ))
                await wait(p, UP, "/mcp")
            runner = PYTHON + [str(ROOT / "router" / "fastmcp_gateway.py"), "--config", str(file)]
            subprocess.run(runner + ["--check"], check=True, env=env)
            processes.append(subprocess.Popen(runner, env=env))
            await wait(port, INGRESS, "/")
            url = f"http://127.0.0.1:{port}/"
            async with Client(StreamableHttpTransport(url, headers={"Authorization": "Bearer " + INGRESS})) as c:
                tools = {t.name: t for t in await c.list_tools()}
                assert set(tools) == {"a__echo", "b__echo", "a__export_file", "b__export_file"}, tools.keys()
                assert tools["a__echo"].inputSchema["properties"]["text"]["type"] == "string"
                assert tools["a__echo"].annotations.readOnlyHint is True
                assert tools["a__echo"].meta["openai/fileParams"] == ["file"]
                a, b = await asyncio.gather(c.call_tool("a__echo", {"text": "one"}), c.call_tool("b__echo", {"text": "two"}))
                assert a.content[0].text == "a:one"
                assert b.content[0].text == "b:two"
                exports = await asyncio.gather(c.call_tool("a__export_file", {}), c.call_tool("b__export_file", {}))
                links = [e.content[0] for e in exports]
                assert all(isinstance(link, ResourceLink) for link in links), links
                assert len({str(link.uri) for link in links}) == 2
                for label, export, link in zip(("a", "b"), exports, links):
                    assert str(link.uri).startswith("mcp-file://tunneldeck/")
                    assert export.structured_content["uri"] == str(link.uri)
                    items = await c.read_resource(link.uri)
                    assert len(items) == 1 and isinstance(items[0], BlobResourceContents)
                    data = base64.b64decode(items[0].blob)
                    assert hashlib.sha256(data).hexdigest() == export.structured_content["sha256"]
                    assert data == label.encode("ascii") * (1024 * 1024)
                for denied_uri in ("mcp-file://fixture/unreviewed.bin", "mcp-file://fixture/artifact.bin", "mcp-file://tunneldeck/" + "0" * 48):
                    try:
                        await c.read_resource(denied_uri)
                    except Exception:
                        continue
                    raise AssertionError("Denied resource was readable: " + denied_uri)
                for denied in ("a__hidden", "hidden", "a__write"):
                    try:
                        await c.call_tool(denied, {})
                    except Exception:
                        continue
                    raise AssertionError("Denied tool was callable: " + denied)
            try:
                async with Client(StreamableHttpTransport(url, headers={"Authorization": "Bearer wrong"})) as c:
                    await c.list_tools()
            except Exception:
                pass
            else:
                raise AssertionError("Unauthorized client accepted")
            print("PASS: real HTTP routing, two upstreams, metadata, read-only, exact allowlist, authentication, file SHA-256 and scoped resources")
        finally:
            for process in reversed(processes):
                process.terminate()
            for process in processes:
                process.wait(timeout=10)


if __name__ == "__main__":
    if len(sys.argv) > 1:
        fixture(int(sys.argv[2]), sys.argv[3])
    else:
        asyncio.run(test())
