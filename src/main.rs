
mod net;
pub mod config;

use config::{TCP_PORT};
use std::io::{self, BufRead};
use std::net::IpAddr;
use net::tcp::{tcp_listener, send_message};
use net::discovery::{listener, ping, PeerTable, cleaning};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

fn main(){

    let peers: PeerTable = Arc::new(Mutex::new(HashMap::new()));
    
    let username = std::env::args().nth(1).unwrap_or_else(|| "anon".to_string());


    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let id = format!("{}-{}", std::process::id(), nanos);

    let listner = peers.clone();
    let listener_id = id.clone();
    let cleaning_peers = peers.clone();
    let tcp_peers = peers.clone();

    let _l = thread::spawn(move || listener(listener_id, listner));
    let _a = thread::spawn(move || ping(id, username));
    let _c = thread::spawn(move|| cleaning(cleaning_peers));

    let _t = thread::spawn(move || tcp_listener(tcp_peers));

    for line in io::stdin().lock().lines(){

        let Ok(line) = line else {
            break;
        };


        let mut parts = line.splitn(3, ' ');
        
        match parts.next() {

            Some("/msg") => {

                let (Some(name), Some(text)) = (parts.next(), parts.next()) else {
                    println!("usage: /msg <name> <text>");
                    continue;
                };

                let target_ip: Option<IpAddr> = peers
                    .lock()
                    .unwrap()
                    .values()
                    .find(|p| p.username == name)
                    .map(|p| p.ip);

                match target_ip {
                    Some(ip) => {
                        if let Err(e) = send_message(ip, text){
                            println!("Sendinf Failed: {e}");
                        }
                    }

                    None => println!("No Such Peer: {name}"),
                }
            }

            Some("/peers") => {

                let list: Vec<String> = peers
                    .lock()
                    .unwrap()
                    .values()
                    .map(|p| format!("{} @ {}", p.username, p.ip))
                    .collect();

                if list.is_empty(){
                    println!("No peers yet!");
                }
                
                else{

                    for entry in &list{
                        println!("{entry}");
                    }
                }
            }
            _ => println!("Only /msg and /peers works"),   
        }
    }
}