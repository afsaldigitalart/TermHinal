use std::net::IpAddr;

pub enum Event{
    PeerOnline {name: String, ip: IpAddr},
    PeerOffline {name:  String},
    MessageReceived {from: String, msg: String},
}

