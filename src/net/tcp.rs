use crate::config::TCP_PORT;
use crate::events::Event;
use crate::net::discovery::{MyGroups, PeerTable};
use crate::net::protocol::WireMessage;
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::io:: {BufRead, BufReader, Write};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;






pub fn tcp_listener(table: PeerTable, tx: Sender<Event>, my_groups: MyGroups){
    let listener = TcpListener::bind(format!("0.0.0.0:{TCP_PORT}"))
        .expect("Failed TCP Binding");

    for stream in listener.incoming(){
        match stream {

            Ok(stream) => {
                let p_table = table.clone();
                let c_tx = tx.clone();
                let c_groups = my_groups.clone();

                thread::spawn(move || client_handle(stream, p_table, c_tx, c_groups));
            }     
            Err(e) => {
                let _ = tx.send(Event::System {
                    text: format!("TCP accept error: {e}"),
                });
            }
        }
    }
}

pub fn client_handle(stream: TcpStream, table: PeerTable, tx: Sender<Event>, my_groups: MyGroups){

    let Ok(peer_addr) = stream.peer_addr() else { return; };
    let name: String = table    
        .lock()
        .unwrap()
        .values()
        .find(|p| p.ip == peer_addr.ip())
        .map(|p|p.username.clone())
        .unwrap_or_else(|| peer_addr.ip().to_string());

    let reader = BufReader::new(stream);

    for line in reader.lines(){
        let Ok(line) = line else {break};

        let text = match serde_json::from_str::<WireMessage>(&line) {
            Ok(s) => s,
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
        }

    }
}

pub fn send_message(ip: IpAddr, msg: &WireMessage) -> std::io::Result<()> {

    let json = serde_json::to_string(msg)
    .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

    let mut stream = TcpStream::connect_timeout(&SocketAddr::new(ip, TCP_PORT), Duration::from_secs(3))?;
    writeln!(stream, "{json}")?;
    Ok(())
}