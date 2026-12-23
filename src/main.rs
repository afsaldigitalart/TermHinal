mod net;
pub mod config;
mod events;
mod ui;

use events::Event;
use ui::UiCommand;
use net::tcp::tcp_listener;
use net::discovery::{listener, ping, PeerTable, cleaning};

use std::collections::HashMap;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::net::tcp;

fn main() {
    let peers: PeerTable = Arc::new(Mutex::new(HashMap::new()));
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

                    // TODO (Step 1): Start the 4 networking threads here using `id`, `username`,
                    // `peers`, and clones of `cmd_event_tx`.
                    // (listener, ping, cleaning, tcp_listener)

                    let udp_tx = tx.clone();
                    let tcp_tx = tx.clone();
                    let ping_tx = tx.clone();
                    let cleaning_tx = tx.clone();

                    let listener_id = id.clone();
                    let ping_id = id.clone();

                    let listener_peer = peers.clone();
                    let cleaning_peer = peers.clone();
                    let tcp_peer = peers.clone();
                
                    thread::spawn(move || listener(listener_id, listener_peer, udp_tx));
                    thread::spawn(move || ping(ping_id, username, ping_tx));
                    thread::spawn(move || cleaning(cleaning_peer, cleaning_tx));
                    thread::spawn(move || tcp_listener(tcp_peer, tcp_tx));
                
                }
                UiCommand::SendMessage { to, ip, text } => {
                    
                    let err_tx = cmd_event_tx.clone();

                    thread::spawn(move || {
                        if let Err(e) = tcp::send_message(ip, &text) {
                            let _ = err_tx.send(Event::System { 
                                text: format!("Error sending to {to}: {e}")
                             });

                        }
                    });
                }
                UiCommand::Quit => break,
            }
        }
    });

    let terminal = ratatui::init();
    ui::run(terminal, initial_username, rx, cmd_tx);
    ratatui::restore();
}
