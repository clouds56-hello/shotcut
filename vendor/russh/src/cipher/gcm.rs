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

// Clip Review uses RustCrypto AES-GCM for OpenSSH (RFC 5647).
use std::marker::PhantomData;

use aes_gcm::{
    AeadInOut, KeyInit,
    aead::consts::{U12, U16},
};
use rand_core::Rng;

use super::super::Error;
use crate::keys::key::safe_rng;
use crate::mac::MacAlgorithm;

pub struct GcmCipher<C>(pub(crate) PhantomData<C>);

impl<C> super::Cipher for GcmCipher<C>
where
    C: KeyInit + AeadInOut<NonceSize = U12, TagSize = U16> + Send + 'static,
{
    fn key_len(&self) -> usize {
        C::key_size()
    }

    fn nonce_len(&self) -> usize {
        12
    }

    fn make_opening_key(
        &self,
        k: &[u8],
        n: &[u8],
        _: &[u8],
        _: &dyn MacAlgorithm,
    ) -> Box<dyn super::OpeningKey + Send> {
        Box::new(Key::<C>::new(k, n))
    }

    fn make_sealing_key(
        &self,
        k: &[u8],
        n: &[u8],
        _: &[u8],
        _: &dyn MacAlgorithm,
    ) -> Box<dyn super::SealingKey + Send> {
        Box::new(Key::<C>::new(k, n))
    }
}

struct Key<C> {
    cipher: C,
    nonce: [u8; 12],
}

impl<C: KeyInit> Key<C> {
    #[allow(clippy::expect_used)] // Key exchange uses key_len() and nonce_len().
    fn new(key: &[u8], nonce: &[u8]) -> Self {
        Self {
            cipher: C::new_from_slice(key).expect("AES key of negotiated size"),
            nonce: nonce.try_into().expect("12-byte GCM nonce"),
        }
    }

    // RFC 5647 section 7.1. Each direction has a fixed four-byte
    // field followed by a big-endian 64-bit invocation counter.
    fn next_nonce(&mut self) -> [u8; 12] {
        let nonce = self.nonce;
        for byte in self.nonce.iter_mut().skip(4).rev() {
            *byte = byte.wrapping_add(1);
            if *byte != 0 {
                break;
            }
        }
        nonce
    }
}

impl<C: KeyInit + AeadInOut<NonceSize = U12, TagSize = U16>> super::OpeningKey for Key<C> {
    fn decrypt_packet_length(
        &self,
        _sequence_number: u32,
        encrypted_packet_length: &[u8],
    ) -> [u8; 4] {
        #[allow(clippy::expect_used)]
        encrypted_packet_length
            .try_into()
            .expect("SSH length probe")
    }

    fn tag_len(&self) -> usize {
        16
    }

    fn open<'a>(
        &mut self,
        _sequence_number: u32,
        ciphertext_and_tag: &'a mut [u8],
    ) -> Result<&'a [u8], Error> {
        let (packet, tag) = ciphertext_and_tag
            .split_last_chunk_mut::<16>()
            .ok_or(Error::DecryptionError)?;
        let (length, body) = packet
            .split_at_mut_checked(super::PACKET_LENGTH_LEN)
            .ok_or(Error::DecryptionError)?;
        let nonce = self.next_nonce();
        self.cipher
            .decrypt_inout_detached((&nonce).into(), length, body.into(), (&*tag).into())
            .map_err(|_| Error::DecryptionError)?;
        Ok(body)
    }
}

impl<C: KeyInit + AeadInOut<NonceSize = U12, TagSize = U16>> super::SealingKey for Key<C> {
    fn padding_length(&self, payload: &[u8]) -> usize {
        let block_size = 16;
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

    fn fill_padding(&self, padding_out: &mut [u8]) {
        safe_rng().fill_bytes(padding_out);
    }

    fn tag_len(&self) -> usize {
        16
    }

    fn seal(
        &mut self,
        _sequence_number: u32,
        plaintext_in_ciphertext_out: &mut [u8],
        tag: &mut [u8],
    ) {
        let nonce = self.next_nonce();
        let (length, body) = plaintext_in_ciphertext_out.split_at_mut(super::PACKET_LENGTH_LEN);
        #[allow(clippy::expect_used)]
        let sealed = self
            .cipher
            .encrypt_inout_detached((&nonce).into(), length, body.into())
            .expect("bounded SSH packet with a four-byte header");
        tag.copy_from_slice(&sealed);
    }
}
