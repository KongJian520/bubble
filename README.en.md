<p align="center">
  <img src="assets/bubble-banner.jpg" alt="Bubble: Ferris the crab underwater surrounded by bubbles" width="100%">
</p>

# Bubble

[简体中文](README.md) | [English](README.en.md)

A Rust-based versatile proxy server that supports SOCKS5, HTTP, and HTTPS protocols, providing fast, efficient, and secure Internet access.

## Table of Contents

- [Quick Start](#quick-start)
- [Command-line Options](#command-line-options)
- [Configuration File](#configuration-file)
  - [Configuration Precedence](#configuration-precedence)
  - [Complete Configuration Example (commented)](#complete-configuration-example-commented)
  - [Field Reference](#field-reference)
- [Authentication](#authentication)
- [HTTP Proxy RFC Behavior](#http-proxy-rfc-behavior)
- [Client Configuration Examples](#client-configuration-examples)
- [Security Notes](#security-notes)
- [Development and Testing](#development-and-testing)
- [License](#license)

## Quick Start

```sh
# Start only the SOCKS5 proxy (default 0.0.0.0:1080)
./bubble --socks5

# Start both SOCKS5 and HTTP proxies
./bubble --socks5 --http

# Start SOCKS5, HTTP and Tunnel services together
./bubble --socks5 --http --tunnel

# Start from a TOML configuration file (recommended)
./bubble --config config.example.toml
```

A complete configuration example is available in [`config.example.toml`](config.example.toml).

## Command-line Options

```text
$ bubble --help
   ___          __    __    __
  / _ ) __ __  / /   / /   / / ___
 / _  |/ // / / _ \ / _ \ / / / -_)
/____/ \_,_/ /_.__//_.__//_/  \__/

A Rust-based versatile proxy server that supports SOCKS5, HTTP, and HTTPS protocols, providing fast, efficient, and secure Internet access.

Usage: bubble [OPTIONS]

Options:
      --config <FILE>                Start from a TOML configuration file. Explicit command-line options override values from the file
      --socks5                       Start the socks5 proxy server on the <socks5-ip>:<socks5-port> address
      --socks5-ip <IP>               Specify the IP address for the socks5 proxy server to listen on [default: 0.0.0.0]
      --socks5-port <PORT>           Specify the port number for the socks5 proxy server to listen on [default: 1080]
      --http                         Start the http proxy server on the <http-ip>:<http-port> address
      --http-ip <IP>                 Specify the IP address for the http proxy server to listen on [default: 0.0.0.0]
      --http-port <PORT>             Specify the port number for the http proxy server to listen on [default: 1081]
      --http-tunnel-addr <ADDR>      Specify the tunnel server address for the http proxy server to forward requests to
      --tunnel                       Start the tunnel server on the <tunnel-ip>:<tunnel-port> address
      --tunnel-ip <IP>               Specify the IP address for the tunnel server to listen on [default: 0.0.0.0]
      --tunnel-port <PORT>           Specify the port number for the tunnel server to listen on [default: 1082]
      --handshake-timeout <SECONDS>  Timeout in seconds for SOCKS5/Tunnel handshake reads and HTTP request headers [default: 10]
      --connect-timeout <SECONDS>    Timeout in seconds for DNS resolution and connecting to an upstream server [default: 10]
      --response-timeout <SECONDS>   Timeout in seconds for waiting for an upstream HTTP response [default: 30]
      --max-connections <COUNT>      Maximum number of concurrent connections accepted by each proxy service [default: 1024]
      --idle-timeout <SECONDS>       Idle timeout in seconds for established proxy connections (0 disables) [default: 300]
  -h, --help                         Print help
  -V, --version                      Print version

Examples:

  Start the socks5 proxy server, listening on '0.0.0.0:1080'

    ./bubble --socks5

  Start the socks5 proxy server, listening on '127.0.0.1:9999'

    ./bubble --socks5 --socks5-ip=127.0.0.1 --socks5-port=9999

  Start the http proxy server, listening on '0.0.0.0:1081'

    ./bubble --http

  Start the http proxy server, listening on '0.0.0.0:9999'

    ./bubble --http --http-port=9999

  Start both the socks5 and http proxy servers simultaneously, listening on their default addresses

    ./bubble --socks5 --http
```

> The block above is the verbatim English output of `bubble --help`.

## Configuration File

Start from a TOML file with `--config <FILE>`:

```sh
bubble --config config.example.toml
```

### Configuration Precedence

1. Explicit command-line options (single-instance CLI options override the **first** listener of that service)
2. Values from the TOML file
3. Built-in defaults

### Complete Configuration Example (commented)

```toml
# First SOCKS5 listener.
# Use [socks5] for one listener or [[socks5]] for multiple listeners.
[[socks5]]
# Enable this listener. Entries present in the file default to true; use false to disable one.
enabled = true
# Listen IP address. Default: "0.0.0.0" (all IPv4 addresses).
ip = "127.0.0.1"
# Listen port. Default: 1080. Each ip:port pair must be unique.
port = 1080
# Require username/password authentication: "enable" or "disable". Default: "disable".
auth = "enable"
# Required when auth = "enable": a TOML table of username = "password".
# Quote username keys containing characters such as @ or .; passwords are ordinary
# TOML strings and may contain special characters.
users = { alice = "change-me", bob = "p@ss:word!" }

# Second SOCKS5 listener with its own independent credentials.
[[socks5]]
enabled = true
ip = "127.0.0.1"
port = 1081
auth = "enable"
users = { carol = "third-secret" }

# HTTP proxy listener.
[http]
# Enable this listener. Entries present in the file default to true.
enabled = true
# Listen IP address. Default: "0.0.0.0".
ip = "127.0.0.1"
# Listen port. Default: 1081.
port = 1082
# Require HTTP proxy authentication (Proxy-Authorization: Basic). Default: "disable".
auth = "enable"
# Required when auth = "enable": credentials used only by this listener.
users = { "dave@example.com" = "d@ve:secret" }
# Optional: forward HTTP CONNECT requests through this Tunnel server.
# If omitted, the HTTP proxy connects directly to the destination.
tunnel_addr = "127.0.0.1:1083"

# Tunnel server listener. It is a pure TCP relay and has no auth/users fields.
[tunnel]
enabled = true
ip = "127.0.0.1"
port = 1083

# Global runtime limits, applied to every listener.
[limits]
# SOCKS5/Tunnel handshake read timeout and HTTP request-header read timeout.
# Seconds, default 10, range 1..=31536000.
handshake_timeout = 10
# Timeout for DNS resolution and connecting to an upstream server.
# Seconds, default 10, range 1..=31536000.
connect_timeout = 10
# Timeout for waiting for upstream HTTP response headers.
# Seconds, default 30, range 1..=31536000.
response_timeout = 30
# Maximum concurrent connections per listener. Default 1024, must be greater than 0.
max_connections = 1024
# Idle timeout for established proxy connections.
# Seconds, default 300; 0 disables it; maximum 31536000.
# Applies to SOCKS5 data streams, HTTP CONNECT tunnels and Tunnel forwarding.
idle_timeout = 300
```

### Field Reference

#### Common service fields (`socks5` / `http`)

| Field | Type | Default | Description |
| --- | --- | --- | --- |
| `enabled` | bool | `true` when present in the config file | Enable or disable this listener; `false` skips the entry |
| `ip` | IP string | `"0.0.0.0"` | Listen IP; IPv4 and IPv6 are supported |
| `port` | port (0–65535) | SOCKS5 `1080`, HTTP `1081` | Listen port; each `ip:port` may appear only once |
| `auth` | `"enable"` / `"disable"` | `"disable"` | Enable username/password authentication for this listener |
| `users` | TOML table | none | Required when `auth = "enable"`, e.g. `users = { alice = "secret" }`; each listener can have its own users |

#### HTTP-only fields

| Field | Type | Default | Description |
| --- | --- | --- | --- |
| `tunnel_addr` | string | none | Optional; forward HTTP CONNECT through this Tunnel server, e.g. `"127.0.0.1:1083"` |

#### Tunnel fields

| Field | Type | Default | Description |
| --- | --- | --- | --- |
| `enabled` | bool | `true` when present in the config file | Enable or disable this Tunnel listener |
| `ip` | IP string | `"0.0.0.0"` | Tunnel listen IP |
| `port` | port (0–65535) | `1082` | Tunnel listen port |

> Tunnel is a pure TCP relay and has no `auth` / `users` settings; writing `auth` under `[tunnel]` is rejected by the TOML parser.

#### `[limits]` fields

| Field | Type | Default | Description |
| --- | --- | --- | --- |
| `handshake_timeout` | integer seconds | `10` | SOCKS5/Tunnel handshake and HTTP request-header read timeout, range 1–31536000 |
| `connect_timeout` | integer seconds | `10` | DNS resolution and upstream connection timeout, range 1–31536000 |
| `response_timeout` | integer seconds | `30` | Timeout waiting for upstream HTTP response headers, range 1–31536000 |
| `max_connections` | positive integer | `1024` | Maximum concurrent connections per listener |
| `idle_timeout` | integer seconds | `300` | Idle timeout for established connections; `0` disables it; maximum 31536000 |

### Additional Configuration Notes

- At least one service listener must be enabled, either in the file or on the command line.
- A listener is identified by `ip` and `port`; multiple listeners must use distinct `ip:port` addresses. Duplicate addresses are rejected before startup with exit code 1.
- `socks5`, `http`, and `tunnel` all support both a single table (`[socks5]`) and an array of tables (`[[socks5]]`).
- Entries present in the config file are enabled by default; set `enabled = false` to disable one.
- Service sections may also be written under `[proxy]`, e.g. `[proxy.socks5]` or `[[proxy.socks5]]`. Defining the same service both at the top level and under `[proxy]` is rejected.
- Unknown fields, invalid IP addresses, invalid TOML, and missing configuration files cause startup to fail with a non-zero exit code.

## Authentication

Each SOCKS5 or HTTP proxy listener can independently require username/password authentication. The Tunnel service is a pure TCP relay and does not perform authentication.

Configure credentials inside each listener's own section in the TOML file:

```toml
[[socks5]]
ip = "127.0.0.1"
port = 1080
auth = "enable"
users = { alice = "change-me", bob = "p@ss:word!" }

[[socks5]]
ip = "127.0.0.1"
port = 1081
auth = "enable"
users = { carol = "third-secret" }

[http]
ip = "127.0.0.1"
port = 1082
auth = "enable"
users = { "dave@example.com" = "d@ve:secret" }
```

### Credential Format

- Only `users = { username = "password", ... }` is accepted: a TOML table mapping usernames to passwords;
- Quote username keys containing characters outside the bare-key set, e.g. `{ "carol@example.com" = "secret" }`;
- Passwords are ordinary TOML strings and support special characters: `:`, `@`, `!`, `#`, `$`, `%`, `&`, `*`, spaces, Unicode, etc.;
  - Inside double-quoted strings, `"` and `\` must follow TOML escaping rules; TOML literal strings such as `users = { bob = 'C:\path\secret' }` are also supported;
- Usernames must be non-empty and must not contain `:`; passwords must be non-empty; duplicate usernames or an empty users table cause startup to fail;
- The following older forms are no longer accepted:
  - `users = ["username:password"]`
  - `users = [["username", "password"]]`
  - `users_file = "..."`
  - a global `[auth]` section
  - boolean `auth = true/false`
  - command-line `--auth-required` / `--auth-users`

### Authentication Details

- **SOCKS5**: RFC 1928 method negotiation with RFC 1929 username/password subnegotiation (`METHOD = 0x02`). Clients that do not offer `0x02` receive `05 FF`; wrong credentials receive `01 01` and the connection is closed.
- **HTTP proxy**: `Proxy-Authorization: Basic ...` as defined by RFC 9110 Section 11.7 and RFC 7617. Missing or invalid credentials receive `407 Proxy Authentication Required` with `Proxy-Authenticate: Basic realm="bubble"`; `Proxy-Authorization` is consumed by the proxy and is not forwarded to origin servers.
- Passwords are never written to logs.
- `auth = "enable" | "disable"` is evaluated per listener; it defaults to `disable`.
- Every auth-enabled listener must provide `users` in its own TOML section.

## HTTP Proxy RFC Behavior

- Forwarded requests and responses have hop-by-hop headers stripped, including every field named in `Connection`, plus `Proxy-Connection`, `Keep-Alive`, `TE`, `Trailer`, `Transfer-Encoding`, `Upgrade`, `Proxy-Authorization`, `Proxy-Authenticate`, and `Proxy-Authentication-Info` (RFC 9110 Section 7.6.1). Matching trailer fields are filtered too.
- The proxy appends `Via: 1.1 bubble` to forwarded requests and responses (RFC 9110 Section 7.6.3).
- For an absolute-form `OPTIONS http://host` whose URI has an empty path and no query component, the request is forwarded as `OPTIONS *` (RFC 9112 Section 3.2.4).
- `OPTIONS` and `TRACE` requests carrying `Max-Forwards` are checked and decremented before forwarding; a value of `0` makes the proxy respond as the final recipient without contacting an upstream (RFC 9110 Section 7.6.2).
- HTTPS must use `CONNECT`; a non-CONNECT `https://` absolute-form request returns `501 Not Implemented` instead of sending plaintext to port 443.
- The Tunnel protocol sends one status byte (`0x00` success, `0x01` failure) after the tunnel server attempts to connect to the target and before raw TCP forwarding starts.

## Client Configuration Examples

### Using the SOCKS5 proxy

**Git:**

```sh
git config --global http.proxy socks5h://<socks5-ip>:<socks5-port>
```

**Curl:**

```sh
curl --proxy socks5h://<socks5-ip>:<socks5-port> https://www.google.com
```

**Ncat:**

```sh
ncat --proxy <socks5-ip>:<socks5-port> --proxy-type socks5 --proxy-dns=remote <hostname> <port>
```

### Using the HTTP proxy

```sh
curl -x http://127.0.0.1:1081 http://example.com
curl -x http://127.0.0.1:1081 https://example.com
```

### Forwarding HTTP CONNECT through the Tunnel service

```sh
# Terminal 1: start the Tunnel server
./bubble --tunnel --tunnel-ip=127.0.0.1 --tunnel-port=1082

# Terminal 2: start the HTTP proxy and forward CONNECT through the Tunnel server
./bubble --http --http-ip=127.0.0.1 --http-port=1081 --http-tunnel-addr=127.0.0.1:1082
```

## Security Notes

- **Proxy authentication is not encrypted on the wire**: SOCKS5 RFC 1929 username/password is plaintext, and HTTP `Proxy-Authorization: Basic` is only Base64 encoding, not encryption. Do not use cleartext proxy authentication over untrusted networks; add TLS or use a trusted tunnel when needed.
- **Tunnel is an unauthenticated pure TCP relay**: by design for hole punching / NAT traversal, anyone able to reach the Tunnel port can request forwarding to any `host:port`. When deployed on the public Internet, restrict access with a firewall, security group, or network isolation.
- Both proxy services listen on `0.0.0.0` by default and authentication is disabled by default; when exposing a proxy, explicitly set `auth = "enable"` with `users` and restrict network access.
- The HTTP proxy does not forward `Proxy-Authorization`, `Proxy-Connection`, or other proxy-only headers to origin servers.
- Passwords are stored in plaintext in the configuration file; restrict file-system permissions on the configuration file.
- Ordinary HTTP absolute-form traffic is forwarded in plaintext; HTTPS should use `CONNECT`.

## Development and Testing

```sh
cargo build
cargo test
cargo clippy --all-targets
cargo fmt --check
```

Current unit tests cover:

- HTTP request/response Host handling, hop-by-hop header stripping, `Via`, `Max-Forwards`, `OPTIONS *`, and CONNECT validation;
- SOCKS5 reply encoding, `REP` error-code mapping, and RFC 1929 authentication;
- HTTP proxy Basic authentication;
- TOML configuration loading, CLI overrides, multiple listeners, auth configuration, duplicate listen addresses, and timeout/connection-limit validation;
- Established-connection idle timeout.

## License

MIT, see [LICENSE](LICENSE).
