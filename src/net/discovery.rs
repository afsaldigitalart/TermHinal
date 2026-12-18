use std::net::{UdpSocket, IpAddr};
use std:: collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::thread;

const PORT: u16 = 8015;

pub struct Peer {

    pub username: String,
    pub ip: IpAddr,
    pub tcp_port: u16,
    pub last_seen: Instant,

}

pub type PeerTable = Arc<Mutex<HashMap<String, Peer>>>;


pub fn listener(my_id: String, table: PeerTable) {
    let socket = UdpSocket::bind(("0.0.0.0", PORT)).expect("Binding Failed");
    println!("[listener] bound on 0.0.0.0:{PORT}");
    let mut buf = [0u8; 512];

    loop {
        let (len, src) = match socket.recv_from(&mut buf) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("[listener] recv error: {e}");
                continue;
            }
        };
        println!("[listener] got {len} bytes from {src}");

        let Ok(text) = std::str::from_utf8(&buf[..len]) else {
            println!("[listener] rejected: not utf8");
            continue;
        };

        let parts: Vec<&str> = text.split('|').collect();
        println!("[listener] parts: {:?}", parts);

        if parts.len() != 3 {
            println!("[listener] rejected: expected 3 parts, got {}", parts.len());
            continue;
        }

        if parts[0] == my_id { continue; }

        let tcp_port: u16 = match parts[2].parse() {
            Ok(p) => p,
            Err(_e) => {
                println!("[listener] rejected: bad port '{}'", parts[2]);
                continue;
            }
        };

        let id = String::from(parts[0]);

        let peer = Peer {
            username: String::from(parts[1]),
            ip: src.ip(),
            tcp_port: tcp_port,
            last_seen: Instant::now(),
        };

        table.lock().unwrap().insert(id, peer);
        println!("[listener] inserted peer '{}'", parts[1]);
    }
}


pub fn ping(id: String, username: String, tcp_port: u16) {
    let socket = UdpSocket::bind("0.0.0.0:0").expect("Binding Failed");
    socket.set_broadcast(true).expect("Broadcast failed");
    println!("[ping] socket ready, local addr: {:?}", socket.local_addr());

    let message = format!("{id}|{username}|{tcp_port}");
    let target = format!("192.168.1.255:{PORT}");

    loop {
        match socket.send_to(message.as_bytes(), &target) {
            Ok(n) => println!("[ping] sent {n} bytes to {target}: {message}"),
            Err(e) => eprintln!("[ping] send error: {e}"),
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

        let count = table.lock().unwrap().len();
        println!("peers: {count}");

    }

}



