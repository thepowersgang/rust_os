//! RFC4862 IPv6 stateless auto-configuration
//! 
//! See also:
//! - RFC4861: Neighbor Discovery
//! - RFC4443: ICMPv6

pub struct State {
	listen_sock: ::syscalls::net::FreeSocket,
	//mac_addr: [u8; 6],
	link_local_addr: [u8; 16],
	prefix_spec: Option<PrefixSpec>,
}
#[derive(PartialEq)]
struct PrefixSpec {
	router: [u8; 16],
	addr: [u8; 16],
	prefix_len: u8,
}
impl State {
	pub fn new(addr: &::syscalls::values::NetworkAddress, _mac_addr: &[u8; 6]) -> Result<State,()>
	{
		let listen_sock = match ::syscalls::net::FreeSocket::create(
			::syscalls::values::SocketAddress {
				port_ty: ::syscalls::values::SocketPortType::Raw as _,
				addr_ty: addr.addr_ty,
				port: 58,	// IPv6 protocol 58 is ICMPv6
				addr: addr.addr,
			},
			::syscalls::values::MaskedSocketAddress {
				addr: ::syscalls::values::SocketAddress {
					port_ty: ::syscalls::values::SocketPortType::Raw as _,
					addr_ty: addr.addr_ty,
					port: 58,
					addr: [0; 16],
				},
				mask: 0,
			},
		)
		{
		Ok(v) => v,
		Err(e) => {
			::syscalls::kernel_log!("IPv6 AutoConf: Failed to make raw socket for ICMPv6: {:?}", e);
			return Err(())
			}
		};

		// Send a router solicitation message.
		{
			let wildcard_dest = ::syscalls::values::SocketAddress {
				port_ty: ::syscalls::values::SocketPortType::Raw as _,
				addr_ty: addr.addr_ty,
				port: 58,	// IPv6 protocol 58 is ICMPv6
				addr: [!0; 16],
			};
			let mut data = [
				ICMP6_TY_ROUTER_SOLICITATION, 0, 0,0,
				0,0,0,0,	// Reserved
				//0,2,	// Option 0 to end the list
			];
			apply_checksum(&Ipv6PseudoHeader::new(58, &addr.addr, &wildcard_dest.addr), &mut data, 2);
			if let Err(e) = listen_sock.send_to(&data, wildcard_dest) {
				::syscalls::kernel_log!("IPv6 AutoConf: Failed to send RouterSolicitation");
				return Err(());
			}
		}


		Ok(State {
			listen_sock,
			link_local_addr: addr.addr,
			//mac_addr: *mac_addr,
			prefix_spec: None,
		})
	}

	pub fn get_wait(&self) -> Option<::syscalls::WaitItem> {
		Some(self.listen_sock.wait_read())
	}

	pub fn poll(&mut self, mgr: &crate::InterfaceManager) {
		::syscalls::kernel_log!("IPv6 AutoConf: poll");
		let mut packet_data = [0; 128];
		while let Some((src, mut data)) = opt_rx_packet(&self.listen_sock, &mut packet_data) {
			::syscalls::kernel_log!("ipv6_ra: Rx");
			// TODO: Need the destination address, as it might be broadcast (which changes the pseudo-header)
			let pseudo_header = Ipv6PseudoHeader::new(src.port as _, &src.addr, &self.link_local_addr);
			let Some(hdr) = Icmp6Header::from_slice(&mut data) else {
				::syscalls::kernel_log!("ipv6_ra: Runt packet");
				/* TODO: Error message */
				continue ;
			};
			if !hdr.validate_checksum(&pseudo_header, data) {
				// TODO: Validate checksum
				// Can't, as we don't know the original destination.
			}
			match hdr.ty {
			ICMP6_TY_ROUTER_ADVERTISEMENT => self.handle_router_advertisement(mgr, src, hdr.code, data),
			_ => {},
			}
		}
	}

	fn handle_router_advertisement(&mut self, mgr: &crate::InterfaceManager, src: ::syscalls::net::SocketAddress, _code: u8, mut tail_data: &[u8])
	{
		let Some(_hdr) = Icmp6RouterAdvertisement::from_slice(&mut tail_data) else {
			::syscalls::kernel_log!("ipv6_ra: Under-sized packet");
			return;
		};
		let mut options = tail_data;
		loop {
			let Some(o) = <u8 as crate::DataParse>::get(&mut options) else {
				::syscalls::kernel_log!("ipv6_ra: End of options (end of list)");
				break ;
			};
			if o == 0 {
				// TODO: Is this valid? WireShark doesn't seem to think so
				::syscalls::kernel_log!("ipv6_ra: End of options (option 0)");
				break ;
			}
			let Some(len) = <u8 as crate::DataParse>::get(&mut options) else {
				::syscalls::kernel_log!("ipv6_ra: Truncated packet (no option length)");
				break ;
			};
			if len == 0 {
				// TODO: Is this valid? WireShark doesn't seem to think so
				::syscalls::kernel_log!("ipv6_ra: Bad packet (option len=0)");
				break ;
			}
			let len = len as usize * 8 - 2;	// Length is in units of 8 bytes, account for 2 bytes consumed.
			::syscalls::kernel_log!("ipv6_ra: Option {}, len={}", o, len);
			// NOTE: Need to account for the 2 bytes already consumed
			if len > options.len() {
				::syscalls::kernel_log!("ipv6_ra: Truncated packet (over-sized option)");
				break;
			}
			let data = options.split_off(..len).unwrap();
			match o {
			0 => unreachable!("Option 0 handled above as the exit condition"),
			ICMP6_ND_OPT_PREFIX_INFORMATION => {
				if data.len() >= 14+16 {
					let prefix_len = data[0];
					let flags = data[1];
					let _flag_on_link = flags & (1 << 7) != 0;
					let flag_auto_config = flags & (1 << 6) != 0;
					let _valid_lifetime = &data[2..][..4];
					let _preferred_lifetime = &data[6..][..4];
					let _reserved = &data[10..][..4];
					let prefix = &data[14..][..16];
					::syscalls::kernel_log!("OnLink={}, AutoConf={}, prefix={:?}/{}",
						_flag_on_link, flag_auto_config, prefix, prefix_len
						);

					// TODO: 
					if flag_auto_config {
						// A prefix shorter (or longer) can't really be used
						if prefix_len != 64 {
							::syscalls::kernel_log!("Prefix wrong length, want /64 got /{}", prefix_len);
							continue ;
						}
						let ll = self.link_local_addr;
						// Combine the router's advertised prefix with the host portion of our link-local address
						let addr = [
							prefix[0],prefix[1],prefix[2],prefix[3],
							prefix[4],prefix[5],prefix[6],prefix[7],
							ll[ 8],ll[ 9],ll[10],ll[11],
							ll[12],ll[13],ll[14],ll[15],
						];
						let prefix_spec = PrefixSpec {
							addr,
							router: src.addr,
							prefix_len,
							};
						// Is the prefix changing?
						if self.prefix_spec.as_ref() != Some(&prefix_spec) {
							// 1. Delete the existing
							if let Some(ref v) = self.prefix_spec {
								mgr.del_address(::syscalls::values::NetworkAddress {
									addr_ty: ::syscalls::values::SocketAddressType::Ipv6 as _,
									addr: v.addr,
								}, v.prefix_len);
								mgr.del_route(syscalls::values::NetworkRoute {
									network: [0; 16], mask: 0,
									gateway: v.router,
									addr_ty: syscalls::values::SocketAddressType::Ipv6 as u8,
									});
							}
							// 2. Add the new one
							mgr.add_address(::syscalls::values::NetworkAddress {
								addr_ty: ::syscalls::values::SocketAddressType::Ipv6 as _,
								addr: prefix_spec.addr,
							}, prefix_spec.prefix_len);
							mgr.add_route(syscalls::values::NetworkRoute {
								network: [0; 16], mask: 0,
								gateway: src.addr,
								addr_ty: syscalls::values::SocketAddressType::Ipv6 as u8,
								});
							// Save the updated prefix
							self.prefix_spec = Some(prefix_spec);
						}
					}
				}
			}
			_ => {},
			}
		}
	}
}

fn opt_rx_packet<'a>(socket: &::syscalls::net::FreeSocket, packet_data: &'a mut [u8]) -> Option<(::syscalls::values::SocketAddress, &'a [u8])>
{
	match socket.recv_from(packet_data)
	{
	Err(::syscalls::net::Error::NoData) => None,
	Err(e) => {
		::syscalls::kernel_log!("ipv6_ra: Error receiving packet {:?}", e);
		None
	},
	Ok((len, remote)) => {
		let packet_data = &packet_data[..len];
		Some( (remote, packet_data, ) )
	},
	}
}

struct Ipv6PseudoHeader {
	next_hdr: u8,
	source: [u16; 8],
	destination: [u16; 8],
}
impl Ipv6PseudoHeader {
	fn new(next_hdr: u8, src: &[u8; 16], dst: &[u8; 16]) -> Self {
		fn to_u16(a: &[u8; 16]) -> [u16; 8] {
			[
				u16::from_be_bytes([a[ 0],a[ 1]]),
				u16::from_be_bytes([a[ 2],a[ 3]]),
				u16::from_be_bytes([a[ 4],a[ 5]]),
				u16::from_be_bytes([a[ 6],a[ 7]]),
				u16::from_be_bytes([a[ 8],a[ 9]]),
				u16::from_be_bytes([a[10],a[11]]),
				u16::from_be_bytes([a[12],a[13]]),
				u16::from_be_bytes([a[14],a[15]]),
			]
		}
		Ipv6PseudoHeader {
			next_hdr,
			source: to_u16(src),
			destination: to_u16(dst),
		}
	}
}

fn calculate_v6_checksum(hdr: &Ipv6PseudoHeader, data: &[u8]) -> u16 {
	network_helpers::ip_checksum::v6_with_pseudo(hdr.next_hdr, hdr.source, hdr.destination, &mut data.iter().copied())
}
fn apply_checksum(hdr: &Ipv6PseudoHeader, data: &mut [u8], offset: usize) {
	let sum = calculate_v6_checksum(hdr, data);
	let sum = sum.to_be_bytes();
	data[offset..][..2].copy_from_slice(&sum);
}

const ICMP6_TY_ROUTER_SOLICITATION: u8 = 133;
const ICMP6_TY_ROUTER_ADVERTISEMENT: u8 = 134;

struct Icmp6Header {
	ty: u8,
	code: u8,
	checksum: u16,
}
impl Icmp6Header {
	fn from_slice(src: &mut &[u8]) -> Option<Icmp6Header> {
		Some(Icmp6Header {
			ty: crate::DataParse::get(src)?,
			code: crate::DataParse::get(src)?,
			checksum: crate::DataParse::get(src)?,
		})
	}
	fn validate_checksum(&self, hdr: &Ipv6PseudoHeader, tail: &[u8]) -> bool {
		let checksum = network_helpers::ip_checksum::v6_with_pseudo(
			hdr.next_hdr, hdr.source, hdr.destination, 
			&mut [self.ty, self.code].iter()
				.chain(self.checksum.to_be_bytes().iter())
				.chain(tail)
				.copied()
		);
		checksum == 0
	}
}

const ICMP6_ND_OPT_SOURCE_LL_ADDRESS: u8 = 1;
const ICMP6_ND_OPT_TARGET_LL_ADDRESS: u8 = 2;
const ICMP6_ND_OPT_PREFIX_INFORMATION: u8 = 3;
const ICMP6_ND_OPT_REDIRECTED_HEADER: u8 = 4;
const ICMP6_ND_OPT_MTU: u8 = 5;

struct Icmp6RouterAdvertisement {
	hop_limit: u8,
	flags: u8,
	router_lifetime: u16,
	reachable_time: u32,
	retransmit_time: u32,
}
impl Icmp6RouterAdvertisement {
	fn from_slice(src: &mut &[u8]) -> Option<Self> {
		Some(Self {
			hop_limit: crate::DataParse::get(src)?,
			flags: crate::DataParse::get(src)?,
			router_lifetime: crate::DataParse::get(src)?,
			reachable_time: crate::DataParse::get(src)?,
			retransmit_time: crate::DataParse::get(src)?,
		})
	}
	//let _flag_managed_config = flags & (1 << 0) != 0;
	//let _flag_other_config = flags & (1 << 1) != 0;
}
