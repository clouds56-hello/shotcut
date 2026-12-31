//! Clip Review's independent packet fixtures, only built for storage tests.
use super::{AES_128_GCM, AES_256_GCM, CHACHA20_POLY1305, CIPHERS, Name};
use crate::{Error, mac::_NONE};
use hex_literal::hex;

// Generated with AsyncSSH 2.23.0 ChachaCipher and GCMCipher. Each pair
// seals the same SSH_MSG_IGNORE twice, with the four-byte length supplied
// separately. The AES counter wraps without changing the fixed IV field.
const PACKET: [u8; 36] =
    hex!("00000020 0e02 0000000c 636c69702066697874757265 000102030405060708090a0b0c0d");
const IV: [u8; 12] = hex!("01020304 ffffffffffffffff");
const FIRST: u32 = 0x01020304;

pub fn verify() {
    check(
        CHACHA20_POLY1305,
        64,
        &[],
        [
            hex!(
                "bc79805b 98c01cb2db1d45c5bd1d049ac1382e01 734814d631ba69db8b7544a32b5123d5 c6b865404ae23e7df627d0870e2608af"
            ),
            hex!(
                "c6471771 89cae3db83581d18a4566f2b95e39467 1dcb2267467b2bf99d4f2885164d185a 40fa601ba102a14d7cd7ceb24188e2b4"
            ),
        ],
    );
    check(
        AES_128_GCM,
        16,
        &IV,
        [
            hex!(
                "00000020 65baaaf8082745b79c84d745669203d1 d0e12ab160ea8d9140a540b30028a441 8fc0d152314f9f722eb94dd644859a8d"
            ),
            hex!(
                "00000020 33eaf71c4e28d9ccc069aa9da01f7743 906fd536cb6b504695d92783cd0c4119 88b77f11ad577cbcf5239559fe462963"
            ),
        ],
    );
    check(
        AES_256_GCM,
        32,
        &IV,
        [
            hex!(
                "00000020 7f3eb9245fcd017708c2f15849b5ed13 3f83ea275690c66bfd93b09aa9493954 91dd793886e296c91024c8023e901334"
            ),
            hex!(
                "00000020 2f57dd5d179d1b1d9297b7ddd9b8c31b 827a5af0d2a20d564ef631566899c814 c6a3828c2073e081d329ade88b1b2c45"
            ),
        ],
    );
}

#[allow(clippy::expect_used, clippy::indexing_slicing)]
fn check(name: Name, key_size: u8, iv: &[u8], expected: [[u8; 52]; 2]) {
    let cipher = CIPHERS.get(&name).expect("registered SSH cipher");
    let key: Vec<_> = (0..key_size).collect();
    assert_eq!(cipher.key_len(), key.len());
    assert_eq!(cipher.nonce_len(), iv.len());
    let mut seal = cipher.make_sealing_key(&key, iv, &[], &_NONE);
    let opening = || cipher.make_opening_key(&key, iv, &[], &_NONE);
    let mut open = opening();
    assert_eq!(open.tag_len(), 16);
    assert_eq!(seal.tag_len(), 16);
    for (seq, mut wire) in (FIRST..).zip(expected) {
        let mut packet = PACKET;
        let mut tag = [0; 16];
        seal.seal(seq, &mut packet, &mut tag);
        assert_eq!(packet, wire[..36]);
        assert_eq!(tag, wire[36..]);
        assert_eq!(open.decrypt_packet_length(seq, &wire[..4]), PACKET[..4]);
        assert_eq!(
            open.open(seq, &mut wire).expect("authenticated packet"),
            &PACKET[4..]
        );
    }

    // Check header, body and tag independently, always with a fresh key.
    for index in [0, 4, 51] {
        let mut wire = expected[0];
        wire[index] ^= 1;
        assert!(matches!(
            opening().open(FIRST, &mut wire),
            Err(Error::DecryptionError)
        ));
    }
    for size in [0, 15, 19, 51] {
        let mut wire = expected[0];
        assert!(opening().open(FIRST, &mut wire[..size]).is_err());
    }
}
