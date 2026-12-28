//! Shared with android/.../core/Protocol.kt. Change both together.
pub const VERSION: u8 = 1;
pub const PORT: u16 = 47654;
pub const DISCOVERY_PORT: u16 = 47655;
pub const MAX_FROM_PHONE: usize = 8 * 1024 * 1024;

pub const HELLO: u8 = 0x01;

// phone -> pc
pub const VIDEO_CONFIG: u8 = 0x02;
pub const VIDEO_FRAME: u8 = 0x03;
pub const STATUS: u8 = 0x04;
pub const PONG: u8 = 0x05;
pub const BYE: u8 = 0x06;
pub const DOORS: u8 = 0x07; // ports of wireless debugging: pairing, connecting (two bytes each, 0 = not open)
pub const SOUND_CONFIG: u8 = 0x08; // AAC, 48 kHz, stereo: the decoder's setup bytes
pub const SOUND_FRAME: u8 = 0x09; // one AAC frame; empty = silence from here

// pc -> phone
pub const TOUCH: u8 = 0x12;
pub const TEXT: u8 = 0x13;
pub const KEY: u8 = 0x14;
pub const SCROLL: u8 = 0x15;
pub const PING: u8 = 0x16;
pub const KEYFRAME: u8 = 0x17;
pub const SETUP: u8 = 0x18; // 1 = the control setup page is open, 0 = closed
pub const SOUND: u8 = 0x19; // 1 = send what the phone plays, 0 = stop
