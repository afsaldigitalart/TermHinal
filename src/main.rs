mod net;
pub mod config;
mod events;
mod ui;
mod encryption;


use events::Event;
use ui::UiCommand;
use net::tcp::tcp_listener;
use net::discovery::{listener, ping, PeerTable, cleaning};

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::net::discovery::MyGroups;
use crate::net::tcp;
use crate::net::protocol::WireMessage;
use crate::encryption::session::Identity;

fn main() {

    
    let peers: PeerTable = Arc::new(Mutex::new(HashMap::new()));
    let identity = Arc::new(Identity::generate().expect("Failed to generate Identity!"));

    let my_groups: MyGroups = Arc::new(Mutex::new(HashSet::new()));
    let initial_username = std::env::args().nth(1);

    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let id = format!("{}-{}", std::process::id(), nanos);

    let (tx, rx) = mpsc::channel::<Event>();
    let (cmd_tx, cmd_rx) = mpsc::channel::<UiCommand>();

    let cmd_event_tx = tx.clone();
    
    let _cmd = thread::spawn(move || {
        let mut net_started = false;

        while let Ok(cmd) = cmd_rx.recv() {
            match cmd {
                UiCommand::SetUsername { username } => {
                    if net_started {

                        continue;
                    }
                    net_started = true;

                    let udp_tx = tx.clone();
                    let tcp_tx = tx.clone();
                    let ping_tx = tx.clone();
                    let cleaning_tx = tx.clone();

                    let listener_id = id.clone();
                    let ping_id = id.clone();

                    let listener_peer = peers.clone();
                    let cleaning_peer = peers.clone();
                    let tcp_peer = peers.clone();

                    let ping_group = my_groups.clone();
                    let tcp_listener_group = my_groups.clone();

                    let tcp_identity = identity.clone();
                    
                    thread::spawn(move || listener(listener_id, listener_peer, udp_tx));
                    thread::spawn(move || ping(ping_id, username, ping_tx, ping_group));
                    thread::spawn(move || cleaning(cleaning_peer, cleaning_tx));
                    thread::spawn(move || tcp_listener(tcp_peer, tcp_tx, tcp_listener_group, tcp_identity));
                
                }
                UiCommand::SendMessage { to, ip, text } => {
                    
                    let err_tx = cmd_event_tx.clone();
                    let send_identity = identity.clone();

                    thread::spawn(move || {

                        let wire = WireMessage::Direct { text };

                        if let Err(e) = tcp::send_message(ip, &wire, &send_identity) {
                            let _ = err_tx.send(Event::System { 
                                text: format!("Error sending to {to}: {e}")
                             });

                        }
                    });
                }
                UiCommand::JoinGroup { group } => {
                    my_groups.lock().unwrap().insert(group);
                }

                UiCommand::LeaveGroup { group } => {
                    my_groups.lock().unwrap().remove(&group);
                }
                UiCommand::SendGroupMessage { group, text } => {
                    let targets: Vec<std::net::IpAddr> = {
                        let map = peers.lock().unwrap();
                        map.values()
                            .filter(|p| p.groups.contains(&group))
                            .map(|p| p.ip)
                            .collect()
                    };

                    for ip in targets {
                        let wire = WireMessage::Group {
                            group: group.clone(),
                            text: text.clone(),
                        };
                        let err_tx = cmd_event_tx.clone();
                        let send_identity = identity.clone();

                        thread::spawn(move || {
                            if let Err(e) = tcp::send_message(ip, &wire, &send_identity) {
                                let _ = err_tx.send(Event::System {
                                    text: format!("Group send to {ip} failed: {e}"),
                                });
                            }
                        });
                    }
                }

                UiCommand::Typing { to_ip, group, active } => {
                    let targets: Vec<std::net::IpAddr> = if let Some(ip) = to_ip {
                        vec![ip]
                    } else if let Some(ref g) = group {
                        let map = peers.lock().unwrap();
                        map.values()
                            .filter(|p| p.groups.contains(g))
                            .map(|p| p.ip)
                            .collect()
                    } else {
                        Vec::new()
                    };

                    for ip in targets {
                        let wire = WireMessage::Typing {
                            group: group.clone(),
                            active,
                        };
                        let send_identity = identity.clone();

                        thread::spawn(move || {
                            let _ = tcp::send_message(ip, &wire, &send_identity);
                        });
                    }
                }

                UiCommand::Quit => break,
            }
        }
    });

    let terminal = ratatui::init();
    ui::run(terminal, initial_username, rx, cmd_tx);
    ratatui::restore();
}
