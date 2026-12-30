# Bubble

A Rust-based versatile proxy server that supports SOCKS5, HTTP, and HTTPS protocols, providing fast, efficient, and secure Internet access.

# Usage
```sh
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

# Configuration file

Bubble can also be started from a TOML configuration file:

```sh
bubble --config config.example.toml
```

Precedence is:

1. Explicit command-line options (single-instance CLI options override the first listener of that service)
2. Values from the TOML file
3. Built-in defaults

A complete example is available in [`config.example.toml`](config.example.toml):

```toml
# Multiple SOCKS5 listeners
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
tunnel_addr = "127.0.0.1:1083"

[tunnel]
ip = "127.0.0.1"
port = 1083

[limits]
handshake_timeout = 10
connect_timeout = 10
response_timeout = 30
max_connections = 1024
idle_timeout = 300
```

Notes:

- At least one service listener must be enabled, either in the file or on the command line.
- A listener is identified by its `ip` and `port`. Multiple listeners must use distinct `ip:port` addresses; a duplicate address causes a bind error and startup fails with a non-zero exit code.
- Both a single table (`[socks5]`) and an array of tables (`[[socks5]]`) are supported for `socks5`, `http`, and `tunnel`. Use `[[socks5]]` to start multiple SOCKS5 listeners, for example:

  ```toml
  [[socks5]]
  ip = "127.0.0.1"
  port = 1080
  auth = "enable"
  users = { alice = "secret" }

  [[socks5]]
  ip = "127.0.0.1"
  port = 1081
  auth = "disable"
  ```

- Entries present in the file are enabled by default; set `enabled = false` to disable an entry.
- Service sections may also be written under `[proxy]`, for example `[proxy.socks5]` or `[[proxy.socks5]]`. Defining the same service both at the top level and under `[proxy]` is rejected.
- `auth = "enable"` or `auth = "disable"` can be set under each `[socks5]` / `[[socks5]]` / `[http]` / `[[http]]` section. The tunnel service is a pure TCP relay and has no auth setting.
- Credentials are configured inside the same service section with a TOML table:
  - `users = { username = "password", ... }`

  Different listeners can use different credentials.
  Passwords are normal TOML strings and may contain special characters (for example `@`, `:`, `!`, `#`, spaces, or Unicode);
  follow TOML escaping rules for `"` and `\` inside basic strings, or use TOML literal strings `'...'`.
- Timeouts are specified in seconds, from 1 to 31536000.
  `handshake_timeout`, `connect_timeout`, and `response_timeout` must be greater
  than 0. `idle_timeout` is the idle timeout for established proxy connections;
  `0` disables it (default 300).
- `idle_timeout` applies to established SOCKS5 data streams, HTTP `CONNECT`
  tunnels, and Tunnel-server forwarding.
- Unknown fields, invalid IP addresses, invalid TOML, and missing files cause startup to fail with a non-zero exit code.

# Authentication

Each SOCKS5 or HTTP proxy listener can independently require username/password
authentication. The tunnel service is a pure TCP relay and does not perform
authentication.

Configure authentication per listener in the TOML configuration file. Every listener carries its own credentials:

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

Credential formats:

- Only `users = { username = "password", ... }` is accepted: a TOML table mapping usernames to passwords. Quote the username key if it contains characters such as `@` or `.`; e.g. `{ "carol@example.com" = "secret" }`. Passwords can contain any characters allowed in a TOML string (see below).

TOML credentials are always inline in the corresponding service section. The string-list form (`users = ["username:password"]`), the username/password pair array (`users = [["username", "password"]]`), the `users_file` field, boolean `auth = true/false`, and the global `[auth]` section are no longer accepted.

Passwords are ordinary TOML strings, so they may contain special characters such as `:`, `@`, `!`, `#`, spaces, or Unicode. Follow TOML escaping rules for `"` and `\` inside basic strings, or use TOML literal strings `'...'` (for example `users = { bob = 'C:\path\secret' }`).

Usernames must be non-empty, must not contain `:`, and passwords must be non-empty. Duplicate usernames cause startup to fail. Control characters in usernames/passwords are not recommended (HTTP Basic, RFC 7617, excludes CTL and colons in user-id).

Authentication details:

- **SOCKS5** uses the RFC 1928 method negotiation with the RFC 1929
  username/password subnegotiation (`METHOD = 0x02`). Clients that do not offer
  method `0x02` receive `05 FF` (no acceptable methods). Wrong credentials
  receive `01 01` and the connection is closed.
- **HTTP proxy** uses `Proxy-Authorization: Basic ...` as defined by RFC 9110
  Section 11.7 and RFC 7617. Requests without valid credentials receive
  `407 Proxy Authentication Required` with
  `Proxy-Authenticate: Basic realm="bubble"`. The `Proxy-Authorization` header
  is consumed by the proxy and is not forwarded to origin servers.
- Passwords are never written to logs.
- `auth = "enable" | "disable"` is evaluated per listener; if omitted, it
  defaults to `disable`.
- Each auth-enabled listener must have `users` in its own TOML section.
  Invalid entries, duplicate usernames, or an empty `users` table cause startup
  to fail with a non-zero exit code.
- Authentication is configured only in the TOML file; the removed CLI options
  `--auth-required` and `--auth-users` are rejected.

# HTTP proxy RFC behavior

- Forwarded requests and responses have hop-by-hop headers stripped, including
  every field named in `Connection`, plus `Proxy-Connection`, `Keep-Alive`,
  `TE`, `Trailer`, `Transfer-Encoding`, `Upgrade`, `Proxy-Authorization`,
  `Proxy-Authenticate`, and `Proxy-Authentication-Info` (RFC 9110 Section
  7.6.1). Trailer fields with matching names are also filtered.
- The proxy appends `Via: 1.1 bubble` to forwarded requests and responses
  (RFC 9110 Section 7.6.3).
- An absolute-form `OPTIONS http://host` with an empty path and no query is
  forwarded as `OPTIONS *` (RFC 9112 Section 3.2.4).
- `OPTIONS` and `TRACE` requests with `Max-Forwards` are checked and
  decremented before forwarding; a value of `0` makes the proxy respond as the
  final recipient without contacting an upstream (RFC 9110 Section 7.6.2).
- HTTPS must use `CONNECT`. A non-CONNECT `https://` absolute-form request is
  rejected with `501 Not Implemented` rather than sending plaintext to port 443.
- The Tunnel protocol sends one status byte (`0x00` success, `0x01` failure)
  after the tunnel server attempts to connect to the target and before raw TCP
  forwarding starts.

# How to configure XXX to use a socks5 proxy server

### Git

```
git config --global http.proxy socks5h://<socks5-ip>:<socks5-port>
```

### Curl

```
curl --proxy socks5h://<socks5-ip>:<socks5-port> https://www.google.com
```

### Ncat

```
ncat --proxy <socks5-ip>:<socks5-port> --proxy-type socks5 --proxy-dns=remote <hostname> <port>
```
