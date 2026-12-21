# TermHinal v1.0.0

### A Lightweight Peer-to-Peer Terminal Chat Application Built with Rust

**TermHinal** is a lightweight, terminal-based peer-to-peer messaging
application developed using Rust. It enables users connected to the same
local area network (LAN) to discover one another automatically and
exchange messages directly, without requiring a centralized messaging
server.

The project explores the fundamentals of computer networking, peer
discovery, TCP/UDP communication, concurrency, and shared-state
management through a practical application.

------------------------------------------------------------------------

## ✨ Features

-   **Automatic Peer Discovery:** Discovers other running TermHinal
    instances on the local network using UDP broadcast.
-   **Peer-to-Peer Messaging:** Sends messages directly between users
    using TCP connections.
-   **Real-Time Message Reception:** Displays incoming messages directly
    in the terminal.
-   **Online Peer Management:** Maintains a list of currently active
    peers.
-   **Automatic Peer Cleanup:** Removes inactive peers from the online
    list after a timeout.
-   **Unique Peer Identification:** Gives each running instance a unique
    identifier.
-   **Multithreaded Architecture:** Runs networking operations
    independently in background threads.
-   **Lightweight:** Uses Rust's standard networking and concurrency
    libraries, with minimal external dependencies.
-   **Command-Line Interface:** Provides commands for discovering peers,
    sending messages, and managing the application.

------------------------------------------------------------------------

## 🛠️ Technology Stack

  Technology   Purpose
  ------------ ---------------------------------------------------
  Rust         Core programming language
  UDP          LAN peer discovery and broadcast
  TCP          Direct message transmission
  Threads      Concurrent networking operations
  `Arc`        Shared ownership across threads
  `Mutex`      Thread-safe access to shared peer information
  `HashMap`    Storage and management of discovered peers
  `if-addrs`   Network interface and broadcast address detection

### Networking Protocols

#### UDP --- Peer Discovery

TermHinal uses UDP broadcasting to announce its presence to other
instances on the local network.

-   Broadcasts discovery messages periodically.
-   Listens for announcements from other peers.
-   Identifies peers using their unique IDs.
-   Updates peer IP addresses and last-seen timestamps.

#### TCP --- Message Transmission

TCP is used for direct communication between discovered peers.

-   Each instance runs a TCP listener.
-   Messages are sent directly to the target peer's IP address.
-   Incoming connections are handled independently.
-   Received messages are displayed in the terminal.

------------------------------------------------------------------------

## > How It Works

TermHinal follows a decentralized peer-to-peer architecture. Every
running instance acts as both a client and a server. There is no central
messaging server responsible for handling conversations.

### 1. Application Startup

When TermHinal starts:

1.  The user provides a username, either interactively or as a
    command-line argument.
2.  The application generates a unique peer ID.
3.  A shared peer table is initialized.
4.  Background networking threads are started.

### 2. Peer Discovery

Each instance periodically broadcasts its unique ID and username over
UDP.

Other instances receive these announcements and add the sender to their
local peer tables.

### 3. Peer Management

The application tracks discovered peers using a shared `HashMap`.

Each peer entry stores information such as:

-   Username
-   IP address
-   Last-seen timestamp

A background cleanup thread periodically checks the peer table and
removes entries that have not been seen within the configured timeout.

### 4. Sending Messages

When a user executes the `/msg` command:

1.  The application searches the peer table for the specified username.
2.  It retrieves the corresponding IP address.
3.  A TCP connection is established with the target peer.
4.  The message is transmitted over the connection.

### 5. Receiving Messages

Each instance continuously listens for incoming TCP connections. When
another peer sends a message, the receiving instance processes it and
displays it in the terminal.

------------------------------------------------------------------------

## 🧵 Multithreaded Architecture

TermHinal uses independent threads for networking operations.

  Thread            Responsibility
  ----------------- ---------------------------------------
  UDP Listener      Receives peer discovery announcements
  UDP Broadcaster   Periodically announces the local peer
  Peer Cleaner      Removes inactive peers
  TCP Listener      Accepts incoming message connections

Incoming TCP connections may be handled using additional threads.

### Shared State Management

Multiple threads need access to the same peer table. TermHinal uses:

-   `Arc` for shared ownership of the peer table across threads.
-   `Mutex` for synchronized access to shared data.
-   `HashMap` for storing peer information.

This allows different networking components to access and update shared
peer information safely.

------------------------------------------------------------------------

## 🚀 Getting Started

### Prerequisites

You need:

-   A computer running an operating system supported by Rust.
-   Rust and Cargo installed.
-   An active local network connection.
-   Network permissions allowing UDP broadcast and TCP communication.

### 1. Install Rust

Install Rust using the official instructions:

<https://www.rust-lang.org/tools/install>

Verify the installation:

``` bash
rustc --version
cargo --version
```

### 2. Clone the Repository

``` bash
git clone https://github.com/afsaldigitalart/TermHinal.git
```

### 3. Navigate to the Project

``` bash
cd TermHinal
```

### 4. Run the Application

``` bash
cargo run
```

You can also provide your username as a command-line argument:

``` bash
cargo run -- afsal
```

If no username is supplied, the application can prompt you to enter one.

### 5. Run Multiple Instances

To test peer discovery and messaging:

1.  Connect two or more computers to the same LAN.
2.  Clone and run TermHinal on each computer.
3.  Choose a different username for each instance.
4.  Wait for automatic peer discovery.
5.  Use `/peers` to view discovered users.
6.  Use `/msg` to send a message to another peer.

------------------------------------------------------------------------

## ⌨️ Available Commands

  Command                Description
  ---------------------- ---------------------------------------
  `/msg <name> <text>`   Sends a message to the specified peer
  `/peers`               Lists currently discovered peers
  `/help`                Displays available commands
  `/quit`                Exits the application

### Example

**Afsal's terminal:**

``` text
Choose a username: alice
> /peers
bob @ 192.168.1.10

> /msg bob Hello Bob!
```

**Jhon's terminal:**

``` text
Choose a username: bob
alice: Hello Bob!
>
```

------------------------------------------------------------------------

## 🌐 Network Configuration

The application uses the following network ports:

  Protocol       Port Purpose
  ---------- -------- ------------------
  UDP          `8015` Peer discovery
  TCP          `7878` Direct messaging

### Network Requirements

-   Devices should be connected to the same local network.
-   UDP broadcast traffic must be permitted by the network.
-   TCP connections on port `7878` must be allowed between peers.
-   Host firewalls must not block the application's network traffic.
-   Client isolation or wireless access-point isolation may prevent peer
    communication.

------------------------------------------------------------------------

## 📂 Project Structure

``` text
TermHinal/
│
├── src/
│   ├── main.rs
│   │
│   ├── config.rs
│   │
│   └── net/
│       ├── mod.rs
│       ├── discovery.rs
│       └── tcp.rs
│
├── Cargo.toml
├── Cargo.lock
└── .gitignore
```

### Module Responsibilities

  -----------------------------------------------------------------------
  File                                Responsibility
  ----------------------------------- -----------------------------------
  `main.rs`                           Application entry point, username
                                      handling, command processing, and
                                      thread initialization

  `config.rs`                         Network port configuration

  `net/discovery.rs`                  UDP peer discovery, broadcasting,
                                      peer tracking, and cleanup

  `net/tcp.rs`                        TCP listener, incoming message
                                      handling, and message transmission

  `Cargo.toml`                        Project metadata and dependencies
  -----------------------------------------------------------------------

------------------------------------------------------------------------

## 📦 Dependencies

TermHinal keeps its external dependencies minimal.

The current external dependency is:

``` toml
[dependencies]
if-addrs = "0.16.0"
```

`if-addrs` is used to retrieve local network interface information and
determine suitable IPv4 broadcast addresses.

The remaining networking, threading, synchronization, and data
structures use Rust's standard library.

------------------------------------------------------------------------

## 🔒 Current Limitations

TermHinal is an early-stage project. Its current implementation focuses
on basic LAN peer discovery and direct messaging.

The following capabilities are not currently implemented:

-   End-to-end message encryption.
-   User authentication and identity verification.
-   Persistent message history.
-   Group conversations.
-   Offline message delivery.
-   Internet-based communication and NAT traversal.
-   Centralized account management.
-   Advanced message delivery and connection status indicators.

> **Security note:** Messages are currently transmitted without
> application-level encryption or authentication. TermHinal should be
> treated as an experimental LAN messaging project, not as a secure
> messaging platform.


------------------------------------------------------------------------

## 🎯 Project Goals

TermHinal is also a practical exploration of systems programming and
computer networking using Rust.

The main learning objectives behind the project include:

-   Understanding TCP and UDP communication.
-   Learning how peer-to-peer architectures work.
-   Implementing LAN broadcast-based service discovery.
-   Understanding multithreaded programming.
-   Working with shared state using `Arc` and `Mutex`.
-   Building modular networking components.
-   Exploring how decentralized applications communicate.

------------------------------------------------------------------------

## 👨‍💻 Author

**Afsal**

-   GitHub: [@afsaldigitalart](https://github.com/afsaldigitalart)
-   Project: [TermHinal](https://github.com/afsaldigitalart/TermHinal)

------------------------------------------------------------------------

```{=html}
<p align="center">
```
`<b>`{=html}Built with Rust 🦀`</b>`{=html}`<br>`{=html} Exploring
networking, concurrency, and peer-to-peer communication.
```{=html}
</p>
```
