use std::net::IpAddr;

/// Events sent FROM background threads (networking, etc.) TO the UI.
pub enum Event {
    PeerOnline { name: String, ip: IpAddr },
    PeerOffline { name: String },
    MessageReceived { from: String, msg: String },
    System { text: String },
    GroupMessageReceived {group: String,from: String, msg: String},
    PeerTyping {from: String, group: Option<String>, active: bool}
}

