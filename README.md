<p align="center">
  <img src="assets/bubble-banner.jpg" alt="Bubble: Ferris the crab underwater surrounded by bubbles" width="100%">
</p>

# Bubble

[简体中文](README.md) | [English](README.en.md)

一个基于 Rust 的多功能代理服务器，支持 SOCKS5、HTTP 和 HTTPS 协议，提供快速、高效、安全的上网访问。

## 目录

- [快速开始](#快速开始)
- [命令行参数](#命令行参数)
- [配置文件](#配置文件)
  - [配置优先级](#配置优先级)
  - [完整配置示例（带注释）](#完整配置示例带注释)
  - [字段说明](#字段说明)
- [认证](#认证)
- [HTTP 代理的 RFC 行为](#http-代理的-rfc-行为)
- [客户端配置示例](#客户端配置示例)
- [安全提示](#安全提示)
- [开发与测试](#开发与测试)
- [License](#license)

## 快速开始

```sh
# 只启动 SOCKS5 代理（默认 0.0.0.0:1080）
./bubble --socks5

# 同时启动 SOCKS5 和 HTTP 代理
./bubble --socks5 --http

# 同时启动 SOCKS5、HTTP、Tunnel 三个服务
./bubble --socks5 --http --tunnel

# 使用 TOML 配置文件启动（推荐）
./bubble --config config.example.toml
```

完整的示例配置见 [`config.example.toml`](config.example.toml)。

## 命令行参数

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

> 以上为程序 `--help` 的原始英文输出。

## 配置文件

通过 `--config <FILE>` 从 TOML 文件启动：

```sh
bubble --config config.example.toml
```

### 配置优先级

1. 显式命令行参数（单实例 CLI 参数会覆盖对应服务的**第一个**监听实例）
2. TOML 配置文件中的值
3. 内置默认值

### 完整配置示例（带注释）

```toml
# 定义第一个 SOCKS5 监听实例。
# 单个实例可以写 [socks5]；多个实例使用 [[socks5]] 数组表。
[[socks5]]
# 是否启用该监听。配置文件中的条目默认启用（true），写 false 可以禁用。
enabled = true
# 监听 IP 地址，默认 "0.0.0.0"（所有 IPv4 地址）。
ip = "127.0.0.1"
# 监听端口，默认 1080。多个实例的 ip:port 必须唯一，重复会在启动前报错。
port = 1080
# 是否要求用户名/密码认证："enable" 或 "disable"，默认 "disable"。
auth = "enable"
# auth = "enable" 时必填：TOML 表，格式为 用户名 = "密码"。
# 用户名包含 @、. 等字符时需加引号；密码是普通 TOML 字符串，支持特殊字符。
users = { alice = "change-me", bob = "p@ss:word!" }

# 第二个 SOCKS5 监听实例，可以使用完全不同的用户名和密码。
[[socks5]]
enabled = true
ip = "127.0.0.1"
port = 1081
auth = "enable"
users = { carol = "third-secret" }

# HTTP 代理监听实例。
[http]
# 是否启用该监听，配置文件中出现的条目默认启用。
enabled = true
# 监听 IP 地址，默认 "0.0.0.0"。
ip = "127.0.0.1"
# 监听端口，默认 1081。
port = 1082
# 是否要求 HTTP 代理认证（Proxy-Authorization: Basic），默认 "disable"。
auth = "enable"
# auth = "enable" 时必填：该监听独立使用的用户表。
users = { "dave@example.com" = "d@ve:secret" }
# 可选：HTTP CONNECT 请求通过该 Tunnel 服务转发。
# 不配置时 HTTP 代理直接连接目标服务器。
tunnel_addr = "127.0.0.1:1083"

# Tunnel 服务监听实例；它是纯 TCP 管道转发，没有 auth/users 字段。
[tunnel]
enabled = true
ip = "127.0.0.1"
port = 1083

# 全局运行限制，适用于所有监听实例。
[limits]
# SOCKS5/Tunnel 握手读取和 HTTP 请求头读取超时，单位秒，默认 10，范围 1..=31536000。
handshake_timeout = 10
# DNS 解析并连接上游服务器的超时，单位秒，默认 10，范围 1..=31536000。
connect_timeout = 10
# 等待上游 HTTP 响应头的超时，单位秒，默认 30，范围 1..=31536000。
response_timeout = 30
# 每个监听实例允许的最大并发连接数，默认 1024，必须大于 0。
max_connections = 1024
# 已建立代理连接的空闲超时，单位秒，默认 300；0 表示禁用；最大 31536000。
# 适用于 SOCKS5 数据流、HTTP CONNECT 隧道和 Tunnel 服务转发。
idle_timeout = 300
```

### 字段说明

#### 服务通用字段（`socks5` / `http`）

| 字段 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `enabled` | bool | `true`（出现在配置文件中时） | 是否启用该监听实例；`false` 时跳过该条目 |
| `ip` | IP 字符串 | `"0.0.0.0"` | 监听 IP，支持 IPv4 与 IPv6 |
| `port` | 端口（0–65535） | SOCKS5 `1080`，HTTP `1081` | 监听端口；同一 `ip:port` 只能出现一次 |
| `auth` | `"enable"` / `"disable"` | `"disable"` | 是否启用该实例的用户名/密码认证 |
| `users` | TOML 表 | 无 | `auth = "enable"` 时必填，例如 `users = { alice = "secret" }`；不同实例可用不同用户集合 |

#### HTTP 专有字段

| 字段 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `tunnel_addr` | 字符串 | 无 | 可选；HTTP CONNECT 通过该 Tunnel 服务转发，例如 `"127.0.0.1:1083"` |

#### Tunnel 字段

| 字段 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `enabled` | bool | `true`（出现在配置文件中时） | 是否启用 Tunnel 监听 |
| `ip` | IP 字符串 | `"0.0.0.0"` | Tunnel 监听 IP |
| `port` | 端口（0–65535） | `1082` | Tunnel 监听端口 |

> Tunnel 是纯 TCP 管道转发，没有 `auth` / `users` 配置；在 `[tunnel]` 中写 `auth` 会被 TOML 解析拒绝。

#### `[limits]` 字段

| 字段 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `handshake_timeout` | 秒（整数） | `10` | SOCKS5/Tunnel 握手及 HTTP 请求头读取超时，范围 1–31536000 |
| `connect_timeout` | 秒（整数） | `10` | DNS 解析与连接上游超时，范围 1–31536000 |
| `response_timeout` | 秒（整数） | `30` | 等待上游 HTTP 响应头超时，范围 1–31536000 |
| `max_connections` | 正整数 | `1024` | 每个监听实例的并发连接上限 |
| `idle_timeout` | 秒（整数） | `300` | 已建立连接空闲超时；`0` 表示禁用；最大 31536000 |

### 配置补充说明

- 至少需要启用一个服务监听（配置文件或命令行）。
- 监听由 `ip` 和 `port` 标识；多个监听必须使用不同的 `ip:port`，重复地址会在启动前直接报错并以退出码 1 结束。
- `socks5`、`http`、`tunnel` 均同时支持单表（`[socks5]`）和数组表（`[[socks5]]`）。
- 配置文件中的条目默认启用；设置 `enabled = false` 可以禁用某个条目。
- 服务节也可以写在 `[proxy]` 下，例如 `[proxy.socks5]`、`[[proxy.socks5]]`；同一个服务不能同时在顶层和 `[proxy]` 下定义。
- 未知字段、非法 IP、非法 TOML、缺失配置文件都会导致启动失败并以非 0 退出码结束。

## 认证

每个 SOCKS5 或 HTTP 代理监听实例都可以独立要求用户名/密码认证；Tunnel 服务是纯 TCP 管道转发，不进行认证。

在 TOML 中为每个监听实例配置自己的凭据：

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

### 凭据格式

- TOML 中**只接受** `users = { username = "password", ... }` 这种 TOML 表写法；
- 用户名包含 `@`、`.`、`-` 以外的字符时加引号，例如 `{ "carol@example.com" = "secret" }`；
- 密码是普通 TOML 字符串，支持特殊字符：`:`、`@`、`!`、`#`、`$`、`%`、`&`、`*`、空格、Unicode 等；
  - 双引号字符串中的 `"` 和 `\` 需要按 TOML 规则转义，也可以使用单引号字面量，例如 `users = { bob = 'C:\path\secret' }`；
- 用户名必须非空且不能包含 `:`；密码必须非空；重复用户名/空用户表会导致启动失败；
- 以下旧写法均不再支持：
  - `users = ["username:password"]`
  - `users = [["username", "password"]]`
  - `users_file = "..."`
  - 全局 `[auth]` 节
  - `auth = true/false` 布尔值
  - 命令行 `--auth-required` / `--auth-users`

### 认证细节

- **SOCKS5**：使用 RFC 1928 的方法协商与 RFC 1929 的用户名/密码子协商（`METHOD = 0x02`）。客户端未提供 `0x02` 时收到 `05 FF`；凭据错误时收到 `01 01` 并关闭连接。
- **HTTP 代理**：使用 RFC 9110 第 11.7 节和 RFC 7617 定义的 `Proxy-Authorization: Basic ...`。没有有效凭据时返回 `407 Proxy Authentication Required`，并带 `Proxy-Authenticate: Basic realm="bubble"`；`Proxy-Authorization` 会被代理消费，不会转发给源站。
- 密码永远不会写入日志；
- `auth = "enable" | "disable"` 按监听实例生效，缺省为 `disable`；
- 每个开启认证的监听实例必须在自己的 TOML 节内提供 `users`。

## HTTP 代理的 RFC 行为

- 转发的请求和响应都会剥离 hop-by-hop 头，包括 `Connection` 中点名的所有字段，以及 `Proxy-Connection`、`Keep-Alive`、`TE`、`Trailer`、`Transfer-Encoding`、`Upgrade`、`Proxy-Authorization`、`Proxy-Authenticate`、`Proxy-Authentication-Info`（RFC 9110 第 7.6.1 节）。同名的 trailer 字段也会被过滤。
- 代理会在转发的请求和响应中追加 `Via: 1.1 bubble`（RFC 9110 第 7.6.3 节）。
- absolute-form 的 `OPTIONS http://host` 如果 URI 路径为空且没有 query 组件，会转发为 `OPTIONS *`（RFC 9112 第 3.2.4 节）。
- `OPTIONS` 和 `TRACE` 请求如果带有 `Max-Forwards`，会在转发前检查并递减；值为 `0` 时，代理作为最终接收者直接响应，不再连接上游（RFC 9110 第 7.6.2 节）。
- HTTPS 必须使用 `CONNECT`；非 CONNECT 的 `https://` absolute-form 请求会返回 `501 Not Implemented`，而不是向 443 端口发送明文。
- Tunnel 协议会在 tunnel 服务尝试连接目标之后、开始原始 TCP 转发之前，发送 1 字节状态码（`0x00` 成功，`0x01` 失败）。

## 客户端配置示例

### 使用 SOCKS5 代理

**Git：**

```sh
git config --global http.proxy socks5h://<socks5-ip>:<socks5-port>
```

**Curl：**

```sh
curl --proxy socks5h://<socks5-ip>:<socks5-port> https://www.google.com
```

**Ncat：**

```sh
ncat --proxy <socks5-ip>:<socks5-port> --proxy-type socks5 --proxy-dns=remote <hostname> <port>
```

### 使用 HTTP 代理

```sh
curl -x http://127.0.0.1:1081 http://example.com
curl -x http://127.0.0.1:1081 https://example.com
```

### HTTP CONNECT 经 Tunnel 转发

```sh
# 终端 1：启动 Tunnel 服务
./bubble --tunnel --tunnel-ip=127.0.0.1 --tunnel-port=1082

# 终端 2：启动 HTTP 代理，CONNECT 通过 Tunnel
./bubble --http --http-ip=127.0.0.1 --http-port=1081 --http-tunnel-addr=127.0.0.1:1082
```

## 安全提示

- **代理认证不加密传输**：SOCKS5 RFC 1929 用户名/密码是明文，HTTP `Proxy-Authorization: Basic` 只是 Base64 编码，不是加密。不要在不可信网络中使用明文代理认证；必要时在外层加 TLS 或可信隧道。
- **Tunnel 是无认证的纯 TCP 转发**：按打洞/穿透用途设计，任何能访问 Tunnel 端口的人都可以请求转发到任意 `host:port`。部署在公网时必须通过防火墙、安全组或网络隔离限制来源。
- 默认监听 `0.0.0.0`，且认证默认关闭；对外提供代理时请显式配置 `auth = "enable"` + `users`，并限制可访问的网络。
- HTTP 代理不会把 `Proxy-Authorization`、`Proxy-Connection` 等代理专用头转发到源站。
- 配置文件中的密码为明文保存，请限制配置文件的文件系统权限。
- 只有连接目标不涉及 TLS 的普通 HTTP absolute-form 会被明文转发；HTTPS 应使用 `CONNECT`。

## 开发与测试

```sh
cargo build
cargo test
cargo clippy --all-targets
cargo fmt --check
```

当前单元测试覆盖：

- HTTP 请求/响应 Host、hop-by-hop 头、`Via`、`Max-Forwards`、`OPTIONS *`、CONNECT 校验；
- SOCKS5 应答编码、`REP` 错误码映射、RFC 1929 认证；
- HTTP 代理 Basic 认证；
- TOML 配置加载、CLI 覆盖、多实例、认证配置、重复监听地址、超时/连接上限校验；
- 数据阶段空闲超时。

## License

MIT，详见 [LICENSE](LICENSE)。
