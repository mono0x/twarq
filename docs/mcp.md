# Connect an MCP client

Import an archive first using the [CLI](../README.md#import).

Runs an MCP server exposing `search_tweets`, `search_likes`, `query` and
`schema` as tools, so MCP clients such as Claude Code can search the
archive. The database is opened read-only.

MCP limits SQLite strings, blobs and rows to 1 MiB and `LIKE` and `GLOB`
patterns to 1,024 bytes. SQLite checks elapsed time periodically between
instructions and interrupts queries after five seconds. A single operation
may take longer. These limits apply only to MCP.

## Connect over stdio

```sh
twarq mcp --db archive.db
```

Configure the client to start `twarq` over stdio:

```json
{
  "mcpServers": {
    "twarq": {
      "command": "twarq",
      "args": ["mcp", "--db", "/path/to/archive.db"]
    }
  }
}
```

## Connect over Streamable HTTP

```sh
twarq mcp --db archive.db --http 127.0.0.1:8080
```

With `--http` the same tools are served over Streamable HTTP at
`http://<addr>/mcp` (`"url"` instead of `"command"` in the client config).
The HTTP server is stateless and has no authentication. It binds only to
loopback addresses. Any local client can read the archive. The loopback
`Host` check guards against DNS rebinding. For remote access, use an
authenticated tunnel or a reverse proxy that enforces authentication and
encrypts traffic.
Configure the proxy or tunnel to send a loopback `Host` header such as
`127.0.0.1:8080` to twarq.
