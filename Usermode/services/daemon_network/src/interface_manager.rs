/// Wrapper around the network management handle for one interface
pub struct InterfaceManager<'a>(&'a ::syscalls::net::Management, usize);
impl<'a> InterfaceManager<'a>
{
	pub fn new(mgmt: &'a ::syscalls::net::Management, iface: usize) -> Self {
		Self(mgmt, iface)
	}
	pub fn index(&self) -> usize {
		self.1
	}

	pub fn add_address(&self, addr: ::syscalls::values::NetworkAddress, mask_bits: u8) {
		self.0.add_address(self.1, addr, mask_bits);
	}
	pub fn del_address(&self, addr: ::syscalls::values::NetworkAddress, mask_bits: u8) {
		self.0.del_address(self.1, addr, mask_bits);
	}

	pub fn add_route(&self, r: ::syscalls::values::NetworkRoute) {
		self.0.add_route(r);
	}
	pub fn del_route(&self, r: ::syscalls::values::NetworkRoute) {
		self.0.del_route(r);
	}
}
