# Local STDIO bridge

An explicit tools-only adapter for an already installed MCP executable. The bridge never installs a package or creates a tunnel. Configure a separate managed Direct profile launching the absolute path to TunnelDeck.exe with arguments ["--bridge","C:\\path\\bridge.json"]. Set the profile endpoint to http://127.0.0.1:<port>/mcp. Choose the exact executable, arguments, working directory and tool names you intend to expose; inspect the upstream first. By default a vault token is required. The request must carry Authorization: Bearer <token>; do not place a token in the URL or command line. If you explicitly accept local access by other processes, set allow_unauthenticated_local to true and leave token_secret_ref empty. Tunnel configuration is a separate manual action; a tunnel may grant remote access to the selected tools. No resources, prompts or sampling forwarded. No automatic retry of calls. On timeout/cancellation verify the upstream result before retrying. The bridge checks its IP policy at startup and before forwarding. Only loopback and exact Host are accepted, browser Origin is rejected.

Example JSON (replace paths and the tool allowlist with actual values):

```json
{"executable":"C:\\Tools\\server.exe","args":[],"cwd":"C:\\Tools","port":9040,"allowed_tools":["example_read"],"token_secret_ref":"bridge-token","allow_unauthenticated_local":false}
```

This is a new source implementation, not yet Windows-tested. Set the saved profile's Bearer probe vault reference to the same token reference for authenticated health checks and inspection. The tunnel client's own authentication/header configuration remains separate. Never expose an unrestricted shell/filesystem gateway by default.

## Interrupted operations

Before a forwarded call the bridge writes a durable data/bridge-state/<port>.pending marker. Timeout, interruption, cancellation or ambiguous result leaves it in place. Subsequent forwarding and automatic restart are blocked. Stop the bridge and inspect the upstream result, then explicitly remove the marker only after resolving the uncertainty. The marker contains no arguments or secrets. Do not clear it automatically.
