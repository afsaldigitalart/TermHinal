use std::net::{UdpSocket, IpAddr, Ipv4Addr};
use std:: collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use if_addrs::{get_if_addrs, IfAddr};
use std::{thread};
use crate::net::protocol::Discovery;

use crate::Event;
use crate::config::{UDP_PORT};


pub struct Peer {

    pub username: String,
    pub ip: IpAddr,
    pub last_seen: Instant,
    pub groups: Vec<String>,

}

pub type PeerTable = Arc<Mutex<HashMap<String, Peer>>>;
pub type MyGroups = Arc<Mutex<HashSet<String>>>;

fn convert_to_vector(group: &MyGroups ) -> Vec<String>{
    
    let groups: Vec<String> = {
            let group = group.lock().unwrap();
            group.iter().cloned().collect()
    };
    groups
}

pub fn listener(my_id: String, table: PeerTable, tx: Sender<Event>) {
    let socket = UdpSocket::bind(("0.0.0.0", UDP_PORT)).expect("Binding Failed");
    let mut buf = [0u8; 2048];

    loop {
        let (len, src) = match socket.recv_from(&mut buf){
            Ok(v) => v,
            Err(e) => {
                let _ = tx.send(Event::System { text: format!("UDP receive error: {e}") });
                continue;
            }
        };

        let Ok(text) = std::str::from_utf8(&buf[..len]) else{
            continue;
        };

        let Ok(packet) = 
            serde_json::from_str::<Discovery>(text) else {
                continue;
            };
        if packet.id == my_id {continue;}

        let peer = Peer {
            username: packet.username, 
            ip: src.ip(),
            last_seen: Instant::now(),
            groups: packet.groups,
        };

        let name = peer.username.clone();
        let ip = peer.ip;
        let old = table.lock().unwrap().insert(packet.id,  peer);

        if old.is_none(){
            let _ = tx.send(Event::PeerOnline {name, ip});
        }

    }
}


pub fn ping(id: String, username: String, tx: Sender<Event>, my_groups: MyGroups) {
    let socket = UdpSocket::bind("0.0.0.0:0").expect("Binding Failed");
    socket.set_broadcast(true).expect("Broadcast failed");

    loop {
        let groups = convert_to_vector(&my_groups);
        let packet = Discovery{
            id: id.clone(),
            username: username.clone(),
            groups,

        };

        let packet_sending = match serde_json::to_string(&packet){
            Ok(s) => s,
            Err(_) => {
                thread::sleep(Duration::from_secs(1));
                continue},
        };

        for addr in broadcast_targets() {
            let target = format!("{addr}:{UDP_PORT}");
            if let Err(e) = socket.send_to(packet_sending.as_bytes(), &target){
                if tx.send(Event::System { text: format!("Error pinging {target}: {e}") }).is_err() {
                    return;
                }
            }
        }
        thread::sleep(Duration::from_secs(3));
    }
}

pub fn cleaning(table: PeerTable, tx: Sender<Event>) {
    loop {
        thread::sleep(Duration::from_secs(2));

        let mut expired: Vec<String> = Vec::new();

        {
            let mut map = table.lock().unwrap();
            map.retain(|_id, peer|{
                let alive = peer.last_seen.elapsed() < Duration::from_secs(10);
                
                if !alive{
                    expired.push(peer.username.clone());
                }
                alive

            });

            expired.retain(|name| !map.values().any(|p| p.username == *name));
        }

        for name in expired {
            let _ = tx.send(Event::PeerOffline { name });
        }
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



