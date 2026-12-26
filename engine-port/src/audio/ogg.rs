//! Unpacks sounds as the audio library wants them: every sample at once.
//!
//! The library can do that itself, but it lets a list grow and copies it in the end, which takes
//! 83 MB for the 28 MB of the forest. That is much for a browser on a phone.

use std::io::{Cursor, ErrorKind};
use std::sync::Arc;

use bevy::prelude::*;
use bevy_kira_audio::prelude::{Frame, StaticSoundData, StaticSoundSettings};
use symphonia::core::audio::{AudioBufferRef, Signal};
use symphonia::core::codecs::{CODEC_TYPE_VORBIS, Decoder};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatReader, Packet};
use symphonia::core::io::MediaSourceStream;
use symphonia::default::codecs::VorbisDecoder;
use symphonia::default::formats::OggReader;

fn open(file: &Arc<[u8]>) -> Result<OggReader, Error> {
    let file = Box::new(Cursor::new(file.clone()));
    OggReader::try_new(MediaSourceStream::new(file, default()), &default())
}

fn next_packet(reader: &mut OggReader) -> Result<Option<Packet>, Error> {
    match reader.next_packet() {
        Ok(packet) => Ok(Some(packet)),
        Err(Error::IoError(error)) if error.kind() == ErrorKind::UnexpectedEof => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn unpack(file: Arc<[u8]>) -> Result<StaticSoundData, Error> {
    // How long it is has to be known first.
    let mut reader = open(&file)?;
    let mut length = 0;
    while let Some(packet) = next_packet(&mut reader)? {
        length += packet.block_dur() as usize;
    }

    let mut reader = open(&file)?;
    let track = reader
        .default_track()
        .ok_or(Error::Unsupported("no track"))?;
    let parameters = &track.codec_params;
    if parameters.codec != CODEC_TYPE_VORBIS {
        return Err(Error::Unsupported("not Vorbis"));
    }
    let rate = parameters.sample_rate;
    let sample_rate = rate.ok_or(Error::Unsupported("no sample rate"))?;
    let mut decoder = VorbisDecoder::try_new(parameters, &default())?;

    let mut block = Vec::new().into_iter();
    let mut result = Ok(());
    let mut next = || {
        while result.is_ok() {
            if let Some(frame) = block.next() {
                return Some(frame);
            }
            match next_block(&mut reader, &mut decoder) {
                Ok(Some(frames)) => block = frames.into_iter(),
                Ok(None) => break,
                Err(error) => result = Err(error),
            }
        }
        None
    };
    // The length of a range is known, so the samples are written where they stay.
    let frames: Arc<[Frame]> = (0..length).map(|_| next().unwrap_or(Frame::ZERO)).collect();
    if next().is_some() {
        return Err(Error::DecodeError("longer than its parts"));
    }
    result?;
    Ok(StaticSoundData {
        sample_rate,
        frames,
        settings: StaticSoundSettings::default(),
        slice: None,
    })
}

fn next_block(
    reader: &mut OggReader,
    decoder: &mut VorbisDecoder,
) -> Result<Option<Vec<Frame>>, Error> {
    let Some(packet) = next_packet(reader)? else {
        return Ok(None);
    };
    let AudioBufferRef::F32(samples) = decoder.decode(&packet)? else {
        return Err(Error::Unsupported("other samples than Vorbis has"));
    };
    let left = samples.chan(0);
    // Both ears hear the same if there is only one channel.
    let right = samples.chan(samples.spec().channels.count().min(2) - 1);
    let frames = left.iter().zip(right);
    Ok(Some(
        frames
            .map(|(&left, &right)| Frame { left, right })
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Recorded with the loader of `bevy_kira_audio` 0.25 on 2026-12-26: the rate, the number of
    /// samples and a hash of them.
    #[test]
    fn every_sample_is_that_of_the_library() {
        const SOUNDS: [(&str, u32, usize, u64); 6] = [
            ("attack", 48000, 29248, 0x079387d1d03770f5),
            ("die", 44100, 45760, 0xd31312f39b90b7c9),
            ("footsteps", 44100, 273536, 0xd6b7c025cd2e9cd6),
            ("forest", 44100, 3689344, 0x098f16e3fe2603fa),
            ("hurt", 44100, 23232, 0x0cc5456a030e45d3),
            ("jump", 44100, 13376, 0x1685c61f65d7f687),
        ];
        for (name, rate, length, hash) in SOUNDS {
            let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/samples");
            let file = std::fs::read(format!("{folder}/{name}.ogg")).expect("a sound");
            let sound = unpack(file.into()).expect("sound");
            assert_eq!(
                (sound.sample_rate, sound.frames.len()),
                (rate, length),
                "{name}"
            );
            let parts = sound
                .frames
                .iter()
                .flat_map(|frame| [frame.left, frame.right]);
            let found = parts.fold(0xcbf29ce484222325_u64, |hash, part| {
                (hash ^ part.to_bits() as u64).wrapping_mul(0x100000001b3)
            });
            assert_eq!(found, hash, "{name}");
        }
    }

    #[test]
    fn a_damaged_sound_is_an_error() {
        assert!(unpack(vec![0; 5000].into()).is_err());
    }
}
