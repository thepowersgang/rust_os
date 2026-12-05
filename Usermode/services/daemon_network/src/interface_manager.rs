/// Wrapper around the network management handle for one interface

// TODO: Should this be kernel-land instead?

pub struct InterfaceManager<'a>(&'a ::syscalls::net::Management, usize);
impl<'a> InterfaceManager<'a>
{
	pub fn new(management_handle: &'a ::syscalls::net::Management, interface_index: usize) -> Self {
		Self(management_handle, interface_index)
	}
	pub fn index(&self) -> usize {
		self.1
	}

	pub fn add_address(&self, addr: ::syscalls::values::NetworkAddress, mask_bits: u8) {
		self.0.add_address(self.1, addr, mask_bits)
	}
	pub fn del_address(&self, addr: ::syscalls::values::NetworkAddress, mask_bits: u8) {
		self.0.del_address(self.1, addr, mask_bits)
	}
	
	pub fn add_route(&self, r: ::syscalls::values::NetworkRoute) {
		self.0.add_route(r)
	}
	pub fn del_route(&self, r: ::syscalls::values::NetworkRoute) {
		self.0.del_route(r)
	}
}
