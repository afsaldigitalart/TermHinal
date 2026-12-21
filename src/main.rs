
mod net;
pub mod config;
mod events;

use events::Event;
use config::{TCP_PORT};
use std::io::{self, Write};
use std::net::IpAddr;
use net::tcp::{tcp_listener, send_message};
use net::discovery::{listener, ping, PeerTable, cleaning};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};



fn print_help(){
    println!("/msg\t Sends Message");
    println!("/peers\t List All Online People");
    println!("/quit\t Stop the App");
    println!("/help\t Prints This");
}   

fn show(text: &str) {
    print!("\r\x1b[2K{text}\n> ");
    io::stdout().flush().unwrap();
}

fn ask_username() -> String {
    loop {
        print!("Choose a username: ");
        io::stdout().flush().unwrap();

        let mut input = String::new();
        match io::stdin().read_line(&mut input) {
            Ok(0) | Err(_) => std::process::exit(0),
            Ok(_) => {}
        }

        let name = input.trim();
        if name.is_empty() || name.contains(' ') || name.contains('|') || name.len() > 20 {
            println!("Invalid name: 1-20 characters, no spaces, no '|'.");
            continue;
        }

        return name.to_string();
    }
}
fn main(){

    let peers: PeerTable = Arc::new(Mutex::new(HashMap::new()));
    
    let username = std::env::args().nth(1).unwrap_or_else(ask_username);


    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let id = format!("{}-{}", std::process::id(), nanos);

    let (tx, rx) = mpsc::channel::<Event>();

    thread::spawn(move || {
    for event in rx {
        match event {
            Event::PeerOnline { name, ip } => {
                show(&format!("{name} is Online! ({ip})"))
            }
            Event::PeerOffline { name } => {
                show(&format!("{name} is Offline"))
            }
            Event::MessageReceived { from, msg } => {
                show(&format!("{from}: {msg}"));
            }
        }
    }
    });

    let listner = peers.clone();
    let listener_id = id.clone();
    let cleaning_peers = peers.clone();
    let tcp_peers = peers.clone();
    
    let tcp_tx = tx.clone();
    let udp_tx = tx.clone();
    let cleaning_tx = tx.clone();

    let _l = thread::spawn(move || listener(listener_id, listner, udp_tx));
    let _a = thread::spawn(move || ping(id, username));
    let _c = thread::spawn(move|| cleaning(cleaning_peers, cleaning_tx));

    let _t = thread::spawn(move || tcp_listener(tcp_peers, tcp_tx));

    loop {

        print!("> ");
        io::stdout().flush().unwrap();

        let mut input = String::new();
        match io::stdin().read_line(&mut input) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }

        let line = input.trim();
        if line.is_empty() {
            continue;
        }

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
                            println!("Sending Failed: {e}");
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

            Some("/help") => {
                print_help();
            }

            Some ("/quit") => {

                println!("Bye!!");
                break;
            }

            _ => print_help(),   
        }
    }
}