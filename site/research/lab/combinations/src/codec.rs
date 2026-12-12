use crate::config::Config;
use crate::transform::Transform;
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum Codec {
    Store,
    Zstd(i32),
    Lz4,
    Deflate,
}

impl Codec {
    pub(crate) fn name(self) -> String {
        match self {
            Self::Store => "store".into(),
            Self::Zstd(level) => format!("zstd{level}"),
            Self::Lz4 => "lz4".into(),
            Self::Deflate => "deflate6".into(),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
#[repr(u8)]
pub(crate) enum Payload {
    Store = 0,
    Zstd = 1,
    Lz4 = 2,
    Deflate = 3,
    Reference = 4,
}

impl Payload {
    pub(crate) fn from_tag(tag: u8) -> Result<Self, String> {
        match tag {
            0 => Ok(Self::Store),
            1 => Ok(Self::Zstd),
            2 => Ok(Self::Lz4),
            3 => Ok(Self::Deflate),
            4 => Ok(Self::Reference),
            _ => Err("unknown payload tag".into()),
        }
    }
}

pub(crate) struct Encoder<'a> {
    config: &'a Config,
    zstd: Option<zstd::bulk::Compressor<'static>>,
}

impl<'a> Encoder<'a> {
    pub(crate) fn new(config: &'a Config) -> Result<Self, String> {
        let zstd = match config.codec {
            Codec::Zstd(level) => Some(zstd::bulk::Compressor::new(level).map_err(codec_error)?),
            _ => None,
        };
        Ok(Self { config, zstd })
    }

    pub(crate) fn encode<'b>(
        &mut self,
        raw: &'b [u8],
    ) -> Result<(Payload, Transform, Cow<'b, [u8]>), String> {
        let transform = self.config.transform;
        if self.config.codec == Codec::Store {
            return Ok((Payload::Store, Transform::Identity, Cow::Borrowed(raw)));
        }

        let transformed = transform.forward(raw);
        let (tag, compressed) = match self.config.codec {
            Codec::Zstd(_) => (
                Payload::Zstd,
                self.zstd
                    .as_mut()
                    .unwrap()
                    .compress(&transformed)
                    .map_err(codec_error)?,
            ),
            Codec::Lz4 => (Payload::Lz4, lz4_flex::block::compress(&transformed)),
            Codec::Deflate => (
                Payload::Deflate,
                miniz_oxide::deflate::compress_to_vec(&transformed, 6),
            ),
            Codec::Store => unreachable!(),
        };
        if self.config.raw_fallback && compressed.len() >= raw.len() {
            Ok((Payload::Store, Transform::Identity, Cow::Borrowed(raw)))
        } else {
            Ok((tag, transform, Cow::Owned(compressed)))
        }
    }
}

#[derive(Default)]
pub(crate) struct Decoder {
    zstd: Option<zstd::bulk::Decompressor<'static>>,
}

impl Decoder {
    pub(crate) fn decode<'a>(
        &mut self,
        payload: &'a [u8],
        codec: Payload,
        transform: Transform,
        length: usize,
    ) -> Result<Cow<'a, [u8]>, String> {
        let decoded = match codec {
            Payload::Store => {
                if payload.len() != length || transform != Transform::Identity {
                    return Err("invalid stored frame".into());
                }
                return Ok(Cow::Borrowed(payload));
            }
            Payload::Zstd => {
                if self.zstd.is_none() {
                    self.zstd = Some(zstd::bulk::Decompressor::new().map_err(codec_error)?);
                }
                let mut out = Vec::new();
                out.try_reserve_exact(length).map_err(codec_error)?;
                self.zstd
                    .as_mut()
                    .unwrap()
                    .decompress_to_buffer(payload, &mut out)
                    .map_err(codec_error)?;
                out
            }
            Payload::Lz4 => lz4_flex::block::decompress(payload, length).map_err(codec_error)?,
            Payload::Deflate => miniz_oxide::inflate::decompress_to_vec_with_limit(payload, length)
                .map_err(codec_error)?,
            Payload::Reference => return Err("reference reached frame decoder".into()),
        };
        if decoded.len() != length {
            return Err("frame output length mismatch".into());
        }
        Ok(Cow::Owned(transform.inverse(decoded)))
    }
}

fn codec_error(error: impl std::fmt::Display) -> String {
    error.to_string()
}
