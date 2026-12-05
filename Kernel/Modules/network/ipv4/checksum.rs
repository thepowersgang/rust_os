pub use network_helpers::ip_checksum::{from_bytes,from_words};

pub fn from_reader(mut reader: crate::nic::PacketReader) -> u16
{
	let len = reader.remain();
	from_bytes( (0 .. len).map(|_| reader.read_u8().unwrap()) )
}
