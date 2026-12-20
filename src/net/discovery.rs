use std::net::{UdpSocket, IpAddr, Ipv4Addr};
use std:: collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use if_addrs::{get_if_addrs, IfAddr};
use std::thread;
use crate::config::{UDP_PORT};


pub struct Peer {

    pub username: String,
    pub ip: IpAddr,
    pub last_seen: Instant,

}

pub type PeerTable = Arc<Mutex<HashMap<String, Peer>>>;


pub fn listener(my_id: String, table: PeerTable) {
    let socket = UdpSocket::bind(("0.0.0.0", UDP_PORT)).expect("Binding Failed");
    let mut buf = [0u8; 512];

    loop {
        let (len, src) = match socket.recv_from(&mut buf){
            Ok(v) => v,
            Err(e) => {
                eprintln!("Error: {e}");
                continue;
            }
        };

        let Ok(text) = std::str::from_utf8(&buf[..len]) else{
            continue;
        };

        let parts: Vec<&str> = text.split('|').collect();
    
        if parts.len()!=2{continue;}

        if parts[0] == my_id {continue;}

        let id = String::from(parts[0]);

        let peer = Peer {
            username: String::from(parts[1]), 
            ip: src.ip(),
            last_seen: Instant::now(),
        };

        table.lock().unwrap().insert(id, peer);

    }
}


pub fn ping(id: String, username: String) {
    let socket = UdpSocket::bind("0.0.0.0:0").expect("Binding Failed");
    socket.set_broadcast(true).expect("Broadcast failed");

    let message = format!("{id}|{username}");

    loop {
        for addr in broadcast_targets() {
            let target = format!("{addr}:{UDP_PORT}");
            if let Err(e) = socket.send_to(message.as_bytes(), &target) {
                eprintln!("[ping] send to {target} failed: {e}");
            }
        }
        thread::sleep(Duration::from_secs(3));
    }
}

pub fn cleaning (table: PeerTable){

    loop{

        thread::sleep(Duration::from_secs(2));
        table.lock().unwrap().retain(|_id, peer|{

            peer.last_seen.elapsed() < Duration::from_secs(15)

        });

    }
}

fn broadcast_targets() -> Vec<Ipv4Addr> {
    let mut targets = Vec::new();

    let Ok(interfaces) = get_if_addrs() else {
        return vec![Ipv4Addr::BROADCAST];
    };

    for iface in interfaces {
        if iface.is_loopback() {
            continue;
        }

        if let IfAddr::V4(v4) = iface.addr {
            let addr = v4.broadcast.unwrap_or_else(|| {
                Ipv4Addr::from(u32::from(v4.ip) | !u32::from(v4.netmask))
            });

            if !targets.contains(&addr) {
                targets.push(addr);
            }
        }
    }

    if targets.is_empty() {
        targets.push(Ipv4Addr::BROADCAST);
    }
    targets
}



