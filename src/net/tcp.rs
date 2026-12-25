use crate::config::TCP_PORT;
use crate::encryption::session::{self, Identity};
use crate::events::Event;
use crate::net::discovery::{MyGroups, PeerTable};
use crate::net::protocol::WireMessage;
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread;
use std::time::Duration;



pub fn tcp_listener(table: PeerTable, tx: Sender<Event>, my_groups: MyGroups, identity: Arc<Identity>){
    let listener = TcpListener::bind(format!("0.0.0.0:{TCP_PORT}"))
        .expect("Failed TCP Binding");

    for stream in listener.incoming(){
        match stream {

            Ok(stream) => {
                let p_table = table.clone();
                let c_tx = tx.clone();
                let c_groups = my_groups.clone();
                let p_identity = identity.clone();

                thread::spawn(move || client_handle(stream, p_table, c_tx, c_groups, p_identity));
            }     
            Err(e) => {
                let _ = tx.send(Event::System {
                    text: format!("TCP accept error: {e}"),
                });
            }
        }
    }
}

pub fn client_handle(mut stream: TcpStream, table: PeerTable, tx: Sender<Event>, my_groups: MyGroups, identity: Arc<Identity>){

    let Ok(peer_addr) = stream.peer_addr() else { return; };
    
    let mut secure = match session::handshake_responder(&mut stream, &identity) {
        Ok(s) => s,
        Err(e) => {
            let _ = tx.send(Event::System {
                text: format!("Handshake failed from {}: {e}", peer_addr.ip()),
            });
            return;
        }
    };

    let name: String = table    
        .lock()
        .unwrap()
        .values()
        .find(|p| p.ip == peer_addr.ip())
        .map(|p|p.username.clone())
        .unwrap_or_else(|| peer_addr.ip().to_string());


    while let Ok(frame) = session::recv_frame(&mut stream){
        let plaintext = match secure.decrypt(&frame) { 
            Ok(b) => b,
            Err(_) => break };

        let text = match serde_json::from_slice::<WireMessage>(&plaintext){
            Ok(m) => m,
            Err(_) => continue,
        };

        match text {
            WireMessage::Direct { text } => {
                let _ = tx.send(Event::MessageReceived { from: name.clone(),  msg: text });
            }
            WireMessage::Group {group, text } => {

                let in_group = my_groups.lock().unwrap().contains(&group);
                if !in_group {
                    continue;
                }
                let _ =  tx.send(Event::GroupMessageReceived {group, from: name.clone(), msg: text } );
            }

            WireMessage::Typing { group, active } => {
                let allowed = match &group {
                    Some(g) => my_groups.lock().unwrap().contains(g),
                    None=> true                    
                };

                if !allowed {continue;}

                let _ = tx.send(Event::PeerTyping { from: name.clone(), group, active });
            }

        }
    }
}

pub fn send_message(ip: IpAddr, msg: &WireMessage, identity: &Identity) -> std::io::Result<()> {
    let json = serde_json::to_vec(msg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

    let mut stream =
        TcpStream::connect_timeout(&SocketAddr::new(ip, TCP_PORT), Duration::from_secs(3))?;
    let mut secure = session::handshake_initiator(&mut stream, identity)?;
    let encrypted = secure
        .encrypt(&json)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    session::send_frame(&mut stream, &encrypted)?;
    Ok(())
}
