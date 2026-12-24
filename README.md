# TermHinal v2.1

### A Lightweight Peer-to-Peer Terminal Chat Application Built with Rust

**TermHinal** is a lightweight, terminal-based peer-to-peer messaging application developed in Rust. It lets users on the same local area network (LAN) discover one another automatically, send direct messages, and create or join serverless group chats using unique shareable codes — all inside a clean `ratatui` terminal UI with no central server.

The project explores computer networking, peer discovery, JSON wire protocols, TCP/UDP communication, multithreading, shared-state synchronization, and channel-based TUI architecture.

---

## ✨ Features

- **Interactive Terminal UI (`ratatui`):** Multi-screen interface with a block-letter `termHinal` banner, username prompt, main menu, Direct Chat, Group Lobby, and Group Chat.
- **Automatic Peer Discovery:** Discovers other TermHinal instances on the same LAN using periodic UDP JSON broadcasts.
- **Direct Peer-to-Peer Messaging:** Sends messages directly between peers over TCP with connection timeouts and per-peer unread counts.
- **Serverless Mesh Group Chat:** Create groups (auto-generating a unique code like `rust#4F9K`), join any group by typing its code, and message only members who belong to that group — no central host required.
- **JSON Wire Protocol (`serde`):** Structured, single-line JSON packets for both UDP discovery and TCP messages (`Direct` / `Group`).
- **Automatic Peer Cleanup:** Removes inactive peers after a timeout without dropping peers that restart quickly.
- **Multithreaded Channel Architecture:** Separates networking threads from the UI thread using two `mpsc` channels (`Event` in, `UiCommand` out).
- **Customizable Theme:** Accent, text, dim, and border colors are configured in `src/config.rs`.

---

## 🛠️ Technology Stack

| Technology | Purpose |
| --- | --- |
| Rust (Edition 2024) | Core programming language |
| `ratatui` | Terminal UI rendering & layout |
| `serde` / `serde_json` | JSON serialization for UDP/TCP packets |
| `if-addrs` | Local IPv4 interface & broadcast address detection |
| UDP | LAN peer & group discovery broadcasts |
| TCP | Direct & group fan-out messaging |
| `std::thread` & `mpsc` | Concurrent networking & UI communication |
| `Arc` / `Mutex` | Thread-safe shared `PeerTable` and `MyGroups` |

---

## 🔄 How It Works

TermHinal follows a **decentralized peer-to-peer architecture**. Every running instance acts as both client and server.

### Architecture Overview

```text
  UDP Listener   (udp_tx)       ──┐
  UDP Ping       (ping_tx)      ──┼──► Event channel (rx) ──► ui::run (main thread)
  Peer Cleaner   (cleaning_tx)  ──┤                                 │
  TCP Listener   (tcp_tx)       ──┤                                 │ cmd_tx
  Command Worker (cmd_event_tx) ──┘                                 ▼
                                                              cmd_rx ──► _cmd thread
```

- **`Event` channel (Background → UI):** `PeerOnline`, `PeerOffline`, `MessageReceived`, `GroupMessageReceived`, `System`.
- **`UiCommand` channel (UI → Background):** `SetUsername`, `SendMessage`, `JoinGroup`, `LeaveGroup`, `SendGroupMessage`, `Quit`.
- Networking threads only start **after** a valid username is submitted (or passed via CLI arg).

### Wire Protocol (`src/net/protocol.rs`)

- **UDP Discovery (port `8015`):** Broadcast every 3 seconds as single-line JSON:
  ```json
  {"id":"1234-999999","username":"alice","groups":["rust#4F9K"]}
  ```
- **TCP Messages (port `7878`):** Sent as newline-delimited JSON with a tagged enum:
  ```json
  {"type":"Direct","text":"Hey Bob!"}
  {"type":"Group","group":"rust#4F9K","text":"Hey everyone!"}
  ```
- Receivers check membership in `MyGroups` before displaying incoming `Group` messages, and senders fan out group messages directly to every peer in `PeerTable` whose `groups` contains the target code.

### Group Codes

- Creating a group (e.g. `rust`) generates a unique shareable code like **`rust#4F9K`**.
- Friends join by selecting **Group Chat → Join with group code** and entering `rust#4F9K`.
- If the creator leaves, the group keeps working for everyone else (serverless mesh).

---

## 🚀 Getting Started

### Prerequisites

- Rust and Cargo installed: <https://www.rust-lang.org/tools/install>
- Two or more devices connected to the same LAN (UDP broadcast & TCP port `7878` allowed through firewalls)

### Run

```bash
git clone https://github.com/afsaldigitalart/TermHinal.git
cd TermHinal
cargo run
```

Or skip the username screen by passing your name directly:

```bash
cargo run -- alice
```

---

## ⌨️ Controls & Commands

### Navigation

| Screen | Keys |
| --- | --- |
| **Username** | Type username · `Enter` Continue · `Esc` / `Ctrl+C` Quit |
| **Main Menu** | `↑`/`↓` or `Tab` Select · `Enter` Open · `Esc` / `Ctrl+C` Quit |
| **Direct Chat** | `↑`/`↓` or `Tab` Switch peer · `Enter` Send · `PgUp`/`PgDn` Scroll · `Esc` Menu |
| **Group Lobby** | `↑`/`↓` or `Tab` Select · `Enter` Open · `c` Create · `j` Join by code · `Esc` Menu |
| **Group Chat** | `↑`/`↓` or `Tab` Switch group · `Enter` Send · `PgUp`/`PgDn` Scroll · `Esc` Lobby |

### Slash Commands

| Command | Where | Description |
| --- | --- | --- |
| `/help` | Direct / Group | Show available commands and keys |
| `/clear` | Direct / Group | Clear the current chat view |
| `/back` | Direct / Group | Go back (`Menu` from DM, `Lobby` from Group) |
| `/menu` | Direct / Group | Jump directly to the Main Menu |
| `/leave` | Group Chat | Leave the current group |
| `/quit` | Direct / Group | Exit TermHinal |

---

## 🌐 Network Configuration

| Protocol | Port | Purpose |
| --- | --- | --- |
| UDP | `8015` | Peer & group discovery broadcasts |
| TCP | `7878` | Direct & group messaging |

### Network Requirements

- Devices must be on the same local network without AP/client isolation.
- UDP broadcast traffic (`8015`) and inbound/outbound TCP (`7878`) must be permitted by host firewalls.

---

## 📂 Project Structure

```text
TermHinal/
├── src/
│   ├── main.rs            # Entry point, command loop, thread orchestration, group fan-out
│   ├── config.rs          # Network ports and UI theme palette
│   ├── events.rs          # Event enum (background threads -> UI)
│   ├── ui.rs              # Multi-screen ratatui terminal UI & UiCommand enum
│   └── net/
│       ├── mod.rs         # Networking module exports
│       ├── protocol.rs    # Serde JSON structs (Discovery, WireMessage)
│       ├── discovery.rs   # UDP broadcast, listener, peer cleanup, MyGroups
│       └── tcp.rs         # TCP listener, message framing, send with timeout
├── Cargo.toml
├── Cargo.lock
└── .gitignore
```

---

## 📦 Dependencies

```toml
[dependencies]
if-addrs = "0.16.0"
ratatui = "0.30.2"
serde = { version = "1.0.230", features = ["derive"] }
serde_json = "1.0.157"
```

---

## 🔒 Current Limitations & Roadmap

The following are planned for future versions:

- End-to-end message encryption (keeping group codes & messages private on the LAN).
- Persistent local storage (SQLite / JSON history & saved joined groups).
- User authentication / identity verification.
- Offline message delivery and sync.
- Internet-based communication / NAT traversal.

> **Security note:** Messages and discovery broadcasts are currently sent in plaintext without encryption or authentication. Treat TermHinal as an experimental LAN messaging app, not a secure messaging platform.

---

## 👨‍💻 Author

**Afsal**

- GitHub: [@afsaldigitalart](https://github.com/afsaldigitalart)
- Project: [TermHinal](https://github.com/afsaldigitalart/TermHinal)
