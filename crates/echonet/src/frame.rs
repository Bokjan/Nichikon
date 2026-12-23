use crate::types::{Eoj, Epc, Esv};

const HEADER: [u8; 2] = [0x10, 0x81];
/// Header, transaction ID, both object codes, service code and property count.
const FIXED_LEN: usize = 12;

/// Why received bytes are not a valid ECHONET Lite frame.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FrameError {
    /// The header is not `1081`, so this is another protocol or a vendor-defined format.
    #[error("unsupported header {0:02X?}")]
    UnsupportedHeader([u8; 2]),
    /// The data ends before the announced content does.
    #[error("frame is truncated")]
    Truncated,
}

/// A Get request must name between 1 and 255 properties.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("a request must contain 1 to 255 properties, got {0}")]
pub struct RequestError(pub usize);

/// One property in a received frame. The value is empty in requests and for refused properties.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Property {
    /// Property code.
    pub epc: Epc,
    /// Property value.
    pub edt: Vec<u8>,
}

/// A received ECHONET Lite frame with any service code. It deliberately cannot be encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Transaction ID, repeated by the answer to a request.
    pub tid: u16,
    /// Source object.
    pub seoj: Eoj,
    /// Destination object.
    pub deoj: Eoj,
    /// Service code.
    pub esv: Esv,
    /// The properties, or the first of the two lists for combined write-and-read services.
    pub properties: Vec<Property>,
    /// The second list of combined write-and-read services, otherwise empty.
    pub second_properties: Vec<Property>,
}

impl Frame {
    /// Parses a complete datagram. The announced lengths must fit into it.
    ///
    /// Bytes after the last property are ignored: they do not make the values before them
    /// ambiguous, and it is not known whether real devices pad their datagrams.
    pub fn decode(data: &[u8]) -> Result<Self, FrameError> {
        let mut reader = Reader(data);
        let header = reader.array()?;
        if header != HEADER {
            return Err(FrameError::UnsupportedHeader(header));
        }
        let tid = u16::from_be_bytes(reader.array()?);
        let seoj = Eoj::from_bytes(reader.array()?);
        let deoj = Eoj::from_bytes(reader.array()?);
        let esv = Esv(reader.byte()?);
        let properties = reader.properties()?;
        let second_properties = if esv.has_two_lists() {
            reader.properties()?
        } else {
            Vec::new()
        };
        if !reader.0.is_empty() {
            tracing::debug!(
                bytes = reader.0.len(),
                "ignoring bytes after the last property"
            );
        }
        Ok(Self {
            tid,
            seoj,
            deoj,
            esv,
            properties,
            second_properties,
        })
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], FrameError> {
        let (head, tail) = self.0.split_at_checked(len).ok_or(FrameError::Truncated)?;
        self.0 = tail;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], FrameError> {
        let (head, tail) = self.0.split_first_chunk().ok_or(FrameError::Truncated)?;
        self.0 = tail;
        Ok(*head)
    }

    fn byte(&mut self) -> Result<u8, FrameError> {
        self.array::<1>().map(|[byte]| byte)
    }

    fn properties(&mut self) -> Result<Vec<Property>, FrameError> {
        let count = self.byte()?;
        (0..count)
            .map(|_| {
                let epc = Epc(self.byte()?);
                let len = self.byte()?;
                let edt = self.take(len.into())?.to_vec();
                Ok(Property { epc, edt })
            })
            .collect()
    }
}

/// A request to read properties of one object: the only message this crate can produce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GetRequest {
    tid: u16,
    deoj: Eoj,
    epcs: Vec<Epc>,
}

impl GetRequest {
    /// Prepares a request for 1 to 255 properties of `deoj`.
    pub fn new(tid: u16, deoj: Eoj, epcs: &[Epc]) -> Result<Self, RequestError> {
        if epcs.is_empty() || epcs.len() > usize::from(u8::MAX) {
            return Err(RequestError(epcs.len()));
        }
        Ok(Self {
            tid,
            deoj,
            epcs: epcs.to_vec(),
        })
    }

    /// The bytes to send.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(FIXED_LEN + 2 * self.epcs.len());
        out.extend(HEADER);
        out.extend(self.tid.to_be_bytes());
        out.extend(Eoj::CONTROLLER.bytes());
        out.extend(self.deoj.bytes());
        out.push(Esv::GET.0);
        out.push(self.epcs.len() as u8);
        for epc in &self.epcs {
            out.extend([epc.0, 0]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer() -> Vec<u8> {
        hex::decode("10811234027D0105FF017203E40122D304FFFFFF18CF0143").unwrap()
    }

    #[test]
    fn request_round_trip() {
        let epcs = [Epc(0xE4), Epc(0xD3)];
        let bytes = GetRequest::new(0xABCD, Eoj::new(0x027D, 1), &epcs)
            .unwrap()
            .encode();
        assert_eq!(
            hex::encode_upper(&bytes),
            "1081ABCD05FF01027D016202E400D300"
        );
        let frame = Frame::decode(&bytes).unwrap();
        assert_eq!((frame.tid, frame.esv), (0xABCD, Esv::GET));
        assert_eq!(
            (frame.seoj, frame.deoj),
            (Eoj::CONTROLLER, Eoj::new(0x027D, 1))
        );
        assert!(frame.properties.iter().map(|p| p.epc).eq(epcs));
        assert!(frame.properties.iter().all(|p| p.edt.is_empty()));
    }

    #[test]
    fn request_property_count_is_checked() {
        let too_many = vec![Epc(0x80); 256];
        assert_eq!(GetRequest::new(1, Eoj::NODE, &[]), Err(RequestError(0)));
        assert_eq!(
            GetRequest::new(1, Eoj::NODE, &too_many),
            Err(RequestError(256))
        );
        let most = GetRequest::new(1, Eoj::NODE, &too_many[1..]).unwrap();
        assert_eq!(Frame::decode(&most.encode()).unwrap().properties.len(), 255);
    }

    #[test]
    fn answer_is_decoded() {
        let frame = Frame::decode(&answer()).unwrap();
        assert_eq!((frame.tid, frame.esv), (0x1234, Esv::GET_RES));
        assert_eq!(frame.seoj, Eoj::new(0x027D, 1));
        assert_eq!(frame.properties[1].edt, [0xFF, 0xFF, 0xFF, 0x18]);
    }

    #[test]
    fn truncation_at_every_byte_is_an_error() {
        let two_lists = hex::decode("1081000105FF01027D016E01DA01460102E40000").unwrap();
        for bytes in [answer(), two_lists] {
            for len in 0..bytes.len() {
                assert_eq!(
                    Frame::decode(&bytes[..len]),
                    Err(FrameError::Truncated),
                    "length {len}"
                );
            }
        }
    }

    #[test]
    fn trailing_bytes_are_ignored() {
        let two_lists = hex::decode("1081000105FF01027D017E01DA0001E40122").unwrap();
        for bytes in [answer(), two_lists] {
            let expected = Frame::decode(&bytes).unwrap();
            for padding in [&[0][..], &[0xFF; 40], &bytes] {
                let padded = [&bytes, padding].concat();
                assert_eq!(Frame::decode(&padded).as_ref(), Ok(&expected));
            }
        }
    }

    #[test]
    fn foreign_headers_are_errors() {
        let mut bytes = answer();
        for header in [[0x10, 0x82], [0x11, 0x81]] {
            bytes[..2].copy_from_slice(&header);
            assert_eq!(
                Frame::decode(&bytes),
                Err(FrameError::UnsupportedHeader(header))
            );
        }
    }

    #[test]
    fn any_service_code_and_corruption_is_tolerated() {
        let mut bytes = answer();
        for esv in 0..=u8::MAX {
            bytes[10] = esv;
            let result = Frame::decode(&bytes);
            assert_eq!(
                result.is_ok(),
                !Esv(esv).has_two_lists(),
                "service {esv:02X}"
            );
        }
        for index in 0..bytes.len() {
            for value in 0..=u8::MAX {
                let mut corrupt = answer();
                corrupt[index] = value;
                let _ = Frame::decode(&corrupt);
            }
        }
    }

    #[test]
    fn combined_service_has_two_lists() {
        let bytes = hex::decode("1081000105FF01027D017E01DA0001E40122").unwrap();
        let frame = Frame::decode(&bytes).unwrap();
        assert_eq!(frame.properties[0].epc, Epc(0xDA));
        assert_eq!(frame.second_properties[0].edt, [0x22]);
    }
}
