//! Calculate an IP checksum

// Calculate a checksum of a sequence of NATIVE ENDIAN (not network) 16-bit words
pub fn from_words(words: impl Iterator<Item=u16>) -> u16
{
	let mut sum = 0;
	for v in words {
		sum += v as usize;
	}
	while sum > 0xFFFF {
		sum = (sum & 0xFFFF) + (sum >> 16);
	}
	!sum as u16
}

pub fn from_bytes(bytes: impl Iterator<Item=u8>) -> u16
{
	from_words(Words(bytes.fuse()))
}

/// Calculate a checksum, including an IPv6 pseudo-header
/// 
/// NOTE: If the size hint of `inner` is incorrect, the checksum will be invalid.
pub fn v6_with_pseudo(next_header: u8, source: [u16; 8], destination: [u16; 8], inner: &mut dyn Iterator<Item=u8>) -> u16 {
	let len = inner.size_hint().0 as u32;
	from_words(
		[].iter().copied()
		.chain(source.iter().copied())
		.chain(destination.iter().copied())
		.chain([
			(len >> 16) as u16,
			(len >> 0) as u16,
			0,
			next_header as u16,
		].iter().copied())
		.chain(Words( inner ))
	)
}

/// Iterator over zero-extended big-endian words
pub struct Words<I>(I);
impl<I> Iterator for Words<I>
where I: Iterator<Item=u8>
{
	type Item = u16;
	
	fn next(&mut self) -> Option<Self::Item> {
		// NOTE: This only really works on fused iterators
		match (self.0.next(),self.0.next()) {
		(Some(a),Some(b)) => Some(u16::from_be_bytes([a,b])),
		(Some(a),None) => Some(u16::from_be_bytes([a,0])),
		(None,_) => None,
		}
	}
}