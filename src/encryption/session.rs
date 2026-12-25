use snow::params::NoiseParams;
use snow::{Builder, HandshakeState, TransportState};
use std::io::{self, Read, Write};
use std::net::TcpStream;

const NOISE_PATTERN: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
const MAX_NOISE_MSG:usize = 65535;


fn snow_to_io(err: snow::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("Noise error: {err}"))
}
pub struct Identity {
    private_key: Vec<u8>,
    pub public_key: Vec<u8>,
}

impl Identity {

    pub fn build_initiator(identity: &Identity) -> Result<HandshakeState, snow::Error>{
        let params: NoiseParams = NOISE_PATTERN.parse()?;
        Builder::new(params)
            .local_private_key(&identity.private_key)?
            .build_initiator()
    }
    
    
    pub fn generate()->Result<Self, snow::Error> {

        let params: NoiseParams = NOISE_PATTERN.parse()?;
        let builder = Builder::new(params);
        let keypair = builder.generate_keypair()?;
    
        Ok(Self { private_key: keypair.private, public_key: keypair.public, })
    }

    pub fn build_responder(identity: &Identity) -> Result<HandshakeState, snow::Error>{
        let params: NoiseParams = NOISE_PATTERN.parse()?;
        Builder::new(params)
            .local_private_key(&identity.private_key)?
            .build_responder()
    }
}

pub struct Session {
    transport: TransportState
}

impl Session {

    pub fn encrypt (&mut self, plain_text: &[u8]) -> Result<Vec<u8>, snow::Error>{
        let mut buf = vec![0u8; MAX_NOISE_MSG];
        let len = self.transport.write_message(plain_text, &mut buf)?;
        buf.truncate(len);
        Ok(buf)
    }

    pub fn decrypt (&mut self, cypher_text: &[u8]) -> Result<Vec<u8>, snow::Error>{
        let mut buf = vec![0u8; MAX_NOISE_MSG];
        let len = self.transport.read_message(cypher_text, &mut buf)?;
        buf.truncate(len);
        Ok(buf)

    }

}

pub fn send_frame(stream: &mut TcpStream, data: &[u8]) -> io::Result<()> {
    let len = u16::try_from(data.len())
    .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Frame Exceeds Bytes"))?;

    stream.write_all(&len.to_be_bytes())?;
    stream.write_all(data)?;
    stream.flush()?;
    Ok(())
}

pub fn recv_frame(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
    let mut len_bytes = [0u8; 2];
    stream.read_exact(&mut len_bytes)?;
    let len = u16::from_be_bytes(len_bytes) as usize;
    let mut data  =  vec![0u8; len];

    stream.read_exact(&mut data)?;
    Ok(data)
}

pub fn handshake_initiator(stream: &mut TcpStream, identity: &Identity) -> io::Result<Session> {
    let mut state = Identity::build_initiator(identity).map_err(snow_to_io)?;
    let mut buf = vec![0u8; MAX_NOISE_MSG];

    let len = state.write_message(&[], &mut buf).map_err(snow_to_io)?;
    send_frame(stream, &buf[..len])?;

    let incoming = recv_frame(stream)?;
    state.read_message(&incoming, &mut buf).map_err(snow_to_io)?;

    let len = state.write_message(&[], &mut buf).map_err(snow_to_io)?;
    send_frame(stream, &buf[..len])?;

    let transport = state.into_transport_mode().map_err(snow_to_io)?;
    Ok(Session { transport })
}

pub fn handshake_responder(stream: &mut TcpStream, identity: &Identity) -> io::Result<Session> {
    let mut state = Identity::build_responder(identity).map_err(snow_to_io)?;
    let mut buf = vec![0u8; MAX_NOISE_MSG];

    let incoming = recv_frame(stream)?;
    state.read_message(&incoming, &mut buf).map_err(snow_to_io)?;

    let len = state.write_message(&[], &mut buf).map_err(snow_to_io)?;
    send_frame(stream, &buf[..len])?;

    let incoming = recv_frame(stream)?;
    state.read_message(&incoming, &mut buf).map_err(snow_to_io)?;
    
    let transport = state.into_transport_mode().map_err(snow_to_io)?;
    Ok(Session { transport })
}