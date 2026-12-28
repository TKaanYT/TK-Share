package com.tkshare.app.core

/** Shared with pc/src/protocol.rs. Change both together. */
object Protocol {
    const val VERSION = 1
    const val PORT = 47654
    const val DISCOVERY_PORT = 47655
    const val MAX_FROM_PC = 64 * 1024

    const val HELLO = 0x01

    // phone -> pc
    const val VIDEO_CONFIG = 0x02
    const val VIDEO_FRAME = 0x03
    const val STATUS = 0x04
    const val PONG = 0x05
    const val BYE = 0x06
    const val DOORS = 0x07 // ports of wireless debugging: pairing, connecting (two bytes each, 0 = not open)
    const val SOUND_CONFIG = 0x08 // AAC, 48 kHz, stereo: the decoder's setup bytes
    const val SOUND_FRAME = 0x09 // one AAC frame; empty = silence from here

    // pc -> phone
    const val TOUCH = 0x12
    const val TEXT = 0x13
    const val KEY = 0x14
    const val SCROLL = 0x15
    const val PING = 0x16
    const val KEYFRAME = 0x17
    const val SETUP = 0x18 // 1 = the control setup page is open, 0 = closed
    const val SOUND = 0x19 // 1 = send what the phone plays, 0 = stop
}
