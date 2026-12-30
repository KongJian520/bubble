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

1. Explicit command-line options
2. Values from the TOML file
3. Built-in defaults

A complete example is available in [`config.example.toml`](config.example.toml):

```toml
[socks5]
enabled = true
ip = "127.0.0.1"
port = 1080

[http]
enabled = true
ip = "127.0.0.1"
port = 1081
tunnel_addr = "127.0.0.1:1082"

[tunnel]
enabled = true
ip = "127.0.0.1"
port = 1082

[limits]
handshake_timeout = 10
connect_timeout = 10
response_timeout = 30
max_connections = 1024
```

Notes:

- At least one of `socks5`, `http`, or `tunnel` must be enabled, either in the file or on the command line.
- Service sections may also be written under `[proxy]`, for example `[proxy.socks5]`, `[proxy.http]`, `[proxy.tunnel]`. Defining the same section both at the top level and under `[proxy]` is rejected.
- Timeouts are specified in seconds and must be greater than 0.
- Unknown fields, invalid IP addresses, invalid TOML, and missing files cause startup to fail with a non-zero exit code.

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
