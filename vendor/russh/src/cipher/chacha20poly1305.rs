// Copyright 2016 Pierre-Étienne Meunier
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
// http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//

// http://cvsweb.openbsd.org/cgi-bin/cvsweb/src/usr.bin/ssh/PROTOCOL.chacha20poly1305?annotate=HEAD

// Clip Review uses RustCrypto's OpenSSH AEAD and a separate length key.
use ssh_cipher::{
    ChaCha20, ChaCha20Poly1305, ChaChaNonce,
    aead::{AeadInOut, KeyInit},
    cipher::{KeyIvInit, StreamCipher},
};
use zeroize::Zeroizing;

use super::super::Error;
use crate::mac::MacAlgorithm;

pub struct SshChacha20Poly1305Cipher {}

impl super::Cipher for SshChacha20Poly1305Cipher {
    fn key_len(&self) -> usize {
        64
    }

    fn make_opening_key(
        &self,
        k: &[u8],
        _: &[u8],
        _: &[u8],
        _: &dyn MacAlgorithm,
    ) -> Box<dyn super::OpeningKey + Send> {
        Box::new(Key::new(k))
    }

    fn make_sealing_key(
        &self,
        k: &[u8],
        _: &[u8],
        _: &[u8],
        _: &dyn MacAlgorithm,
    ) -> Box<dyn super::SealingKey + Send> {
        Box::new(Key::new(k))
    }
}

struct Key {
    body: ChaCha20Poly1305,
    length: Zeroizing<[u8; 32]>,
}

impl Key {
    // The key exchange supplies exactly key_len() bytes. OpenSSH puts
    // the payload key first and the packet length key second.
    #[allow(clippy::expect_used)]
    fn new(key: &[u8]) -> Self {
        let (body, length) = key.split_at(32);
        Self {
            body: ChaCha20Poly1305::new_from_slice(body).expect("32-byte SSH payload key"),
            length: Zeroizing::new(length.try_into().expect("32-byte SSH length key")),
        }
    }

    fn nonce(seq: u32) -> ChaChaNonce {
        u64::from(seq).to_be_bytes().into()
    }

    fn crypt_length(&self, nonce: &ChaChaNonce, length: &mut [u8]) {
        ChaCha20::new((&*self.length).into(), nonce).apply_keystream(length);
    }
}

impl super::OpeningKey for Key {
    fn decrypt_packet_length(
        &self,
        sequence_number: u32,
        encrypted_packet_length: &[u8],
    ) -> [u8; 4] {
        #[allow(clippy::expect_used)]
        let mut length: [u8; 4] = encrypted_packet_length
            .try_into()
            .expect("SSH length probe");
        self.crypt_length(&Self::nonce(sequence_number), &mut length);
        length
    }

    fn tag_len(&self) -> usize {
        16
    }

    fn open<'a>(
        &mut self,
        sequence_number: u32,
        ciphertext_and_tag: &'a mut [u8],
    ) -> Result<&'a [u8], Error> {
        // Authenticate the original encrypted length, not the framing probe.
        let (packet, tag) = ciphertext_and_tag
            .split_last_chunk_mut::<16>()
            .ok_or(Error::DecryptionError)?;
        let (length, body) = packet
            .split_at_mut_checked(super::PACKET_LENGTH_LEN)
            .ok_or(Error::DecryptionError)?;
        self.body
            .decrypt_inout_detached(
                &Self::nonce(sequence_number),
                length,
                body.into(),
                (&*tag).into(),
            )
            .map_err(|_| Error::DecryptionError)?;
        Ok(body)
    }
}

impl super::SealingKey for Key {
    fn padding_length(&self, payload: &[u8]) -> usize {
        let block_size = 8;
        let extra_len = super::PACKET_LENGTH_LEN + super::PADDING_LENGTH_LEN;
        let padding_len = if payload.len() + extra_len <= super::MINIMUM_PACKET_LEN {
            super::MINIMUM_PACKET_LEN - payload.len() - super::PADDING_LENGTH_LEN
        } else {
            block_size - ((super::PADDING_LENGTH_LEN + payload.len()) % block_size)
        };
        if padding_len < super::PACKET_LENGTH_LEN {
            padding_len + block_size
        } else {
            padding_len
        }
    }

    // As explained in "SSH via CTR mode with stateful decryption" in
    // https://openvpn.net/papers/ssh-security.pdf, the padding doesn't need to
    // be random because we're doing stateful counter-mode encryption. Use
    // fixed padding to avoid PRNG overhead.
    fn fill_padding(&self, padding_out: &mut [u8]) {
        for padding_byte in padding_out {
            *padding_byte = 0;
        }
    }

    fn tag_len(&self) -> usize {
        16
    }

    fn seal(
        &mut self,
        sequence_number: u32,
        plaintext_in_ciphertext_out: &mut [u8],
        tag: &mut [u8],
    ) {
        let nonce = Self::nonce(sequence_number);
        let (length, body) = plaintext_in_ciphertext_out.split_at_mut(super::PACKET_LENGTH_LEN);
        self.crypt_length(&nonce, length);
        #[allow(clippy::expect_used)]
        let sealed = self
            .body
            .encrypt_inout_detached(&nonce, length, body.into())
            .expect("bounded SSH packet with a four-byte header");
        tag.copy_from_slice(&sealed);
    }
}
