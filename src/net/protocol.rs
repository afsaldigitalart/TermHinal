use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug)]
pub struct Discovery{
    pub id: String,
    pub username: String,
    pub groups: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(tag="type")]
pub enum WireMessage {
    Direct{text: String},

    Group {
        group:String,
        text: String
    },

    Typing {
        group: Option<String>,
        active: bool,
    }
}
