use crate::config::TCP_PORT;
use crate::events::Event;
use crate::net::discovery::PeerTable;
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::io:: {BufRead, BufReader, Write};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;


pub fn tcp_listener(table: PeerTable, tx: Sender<Event>){
    let listener = TcpListener::bind(format!("0.0.0.0:{TCP_PORT}"))
        .expect("Failed TCP Binding");

    for stream in listener.incoming(){
        match stream {

            Ok(stream) => {
                let p_table = table.clone();
                let c_tx = tx.clone();
                thread::spawn(move || client_handle(stream, p_table, c_tx));
            }     
            Err(e)=> eprintln!("[tcp] accept error: {e}"),     
        }
    }
}

pub fn client_handle(stream: TcpStream, table: PeerTable, tx: Sender<Event>){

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
        match line{
            Ok(line) => {
                let _ = tx.send(Event::MessageReceived { from: name.clone(), msg: line });
            }
            Err(_) => break,

        }

    }
}

pub fn send_message(ip: IpAddr, text: &str) -> std::io::Result<()> {
    let mut stream = TcpStream::connect_timeout(&SocketAddr::new(ip, TCP_PORT), Duration::from_secs(3))?;
    writeln!(stream, "{text}")?;
    Ok(())
}