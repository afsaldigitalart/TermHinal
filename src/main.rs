
mod net;
use net::discovery::{listener, ping, PeerTable};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::net::discovery::cleaning;

fn main(){

    let peers: PeerTable = Arc::new(Mutex::new(HashMap::new()));
    
    let username = std::env::args().nth(1).unwrap_or_else(|| "anon".to_string());
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let id = format!("{}-{}", std::process::id(), nanos);

    let listner = peers.clone();
    let listener_id = id.clone();
    let cleaning_peers = peers.clone();

    let l = thread::spawn(move || listener(listener_id, listner));
    let a = thread::spawn(move || ping(id, username, 7878));
    let c = thread::spawn(move|| cleaning(cleaning_peers));

    l.join().unwrap();
    a.join().unwrap();
    c.join().unwrap();
}