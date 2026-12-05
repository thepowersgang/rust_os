//! Network management daemon
//!
//! Tasks:
//! - Configure interfaces using DHCP or other methods
// cspell:ignore IFace NetMgmt
use std::collections::btree_map::Entry;

use self::interface_manager::InterfaceManager;
mod interface_manager;
mod dhcp;
mod ipv6_autoconf;

struct Interface {
	info: ::syscalls::values::NetworkInterface,
	state_v4: Ipv4State,
	state_v6: Ipv6State,
}
enum Ipv4State {
	Unconfigured,
	StaticConfigured,

	Dhcp(dhcp::Dhcp),
}
enum Ipv6State {
	/// Not (yet) configured in any way
	Unconfigured,
	/// Static configuration, no monitoring needed
	StaticConfigured,

	/// Running standard auto-configuration
	Autoconf(ipv6_autoconf::State),
}

fn main() {
	// Get the kernel-provided network management handle
	let net_mgr: ::syscalls::net::Management = ::syscalls::threads::S_THIS_PROCESS.receive_object("NetMgmt").unwrap();

	// TODO: Load a configuration file

	let mut interfaces = ::std::collections::BTreeMap::<usize,Interface>::new();
	let mut waits = Vec::new();
	loop {
		waits.clear();
		::syscalls::kernel_log!("daemon_network: POLL");
		// Monitor network interfaces in the kernel
		for iface_idx in 0 .. {
			match ::syscalls::net::Management::get_interface(iface_idx)
			{
			Some(Some(iface)) => {
				::syscalls::kernel_log!("IFace#{iface_idx}: {:x?}", iface.mac_addr);
				match interfaces.entry(iface_idx)
				{
				Entry::Occupied(mut exist) => {
					// TODO: Is checking the MAC a good thing? It is only to confirm that this is the same interface and not a new one
					// in a reused slot.
					if exist.get().info.mac_addr != iface.mac_addr {
						// If reuse happens, then remove the original and add the new one?
						// - What does removing mean? and will some level of de-config be needed? Routes?
						let prev = exist.insert(add_iface(InterfaceManager::new(&net_mgr, iface_idx), iface));
						remove_iface(/*&net_mgr, */prev);
					}
					else {
						// No change
					}
				},
				Entry::Vacant(slot) => {
					slot.insert(add_iface(InterfaceManager::new(&net_mgr, iface_idx), iface));
				}
				}
			},
			Some(None) => {
				::syscalls::kernel_log!("IFace#{iface_idx}: Empty");
				if let Some(v) = interfaces.remove(&iface_idx) {
					// Removed interface
					remove_iface(v);
				}
			},
			None => {
				::syscalls::kernel_log!("IFace#{iface_idx}: END");
				break
			},
			}
		}
		
		for (&idx,iface) in interfaces.iter_mut()
		{
			let im = InterfaceManager::new(&net_mgr, idx);
			match &mut iface.state_v4 {
			Ipv4State::Unconfigured => {
				// Re-attempt config?
			},
			Ipv4State::StaticConfigured => {},
			Ipv4State::Dhcp(dhcp_state) => dhcp_state.poll(&im),
			}
			match &mut iface.state_v6 {
			Ipv6State::Unconfigured => {
				// Re-attempt config?
			},
			Ipv6State::StaticConfigured => {},
			Ipv6State::Autoconf(state) => state.poll(&im),
			}
		}

		for (_,v) in &interfaces {
			match &v.state_v4 {
			Ipv4State::Unconfigured => {},
			Ipv4State::StaticConfigured => {},
			Ipv4State::Dhcp(dhcp_state) => if let Some(v) = dhcp_state.get_wait() { waits.push(v) },
			}
			match &v.state_v6 {
			Ipv6State::Unconfigured => {},
			Ipv6State::StaticConfigured => {},
			Ipv6State::Autoconf(state) => if let Some(v) = state.get_wait() { waits.push(v) },
			}
		}

		waits.push(net_mgr.wait_nic_update());

		// TODO: Timeout is disabled because it's unimplemented in the kernel :(
		//::syscalls::threads::wait(&mut waits, ::syscalls::system_ticks() + 10_000);
		::syscalls::threads::wait(&mut waits, !0);
	}
}

fn remove_iface(_: Interface) {
	// Clear any provided routes etc, but don't touch the interface itself (can't do that here anyway, don't have the `NetworkManagement` handle)
}

fn make_v4a([a,b,c,d]: [u8; 4]) -> [u8; 16] {
	[a,b,c,d,  0,0,0,0, 0,0,0,0, 0,0,0,0]
}
fn make_ipv4(a: [u8; 4]) -> ::syscalls::values::NetworkAddress {
	::syscalls::values::NetworkAddress {
		addr_ty: ::syscalls::values::SocketAddressType::Ipv4 as _,
		addr: make_v4a(a),
	}
}
fn make_ipv6_ll_mac(mac: [u8; 6]) -> ::syscalls::values::NetworkAddress {
	::syscalls::values::NetworkAddress {
		addr_ty: ::syscalls::values::SocketAddressType::Ipv6 as _,
		addr: [
			0xfe, 0x80, 0,0, 0,0,0,0,
			// TODO: Proper SLAAC suffix for MAC
			0,0, mac[0],mac[1], mac[2],mac[3],mac[4],mac[5],
			]
	}
}
fn add_iface(iface_mgr: InterfaceManager, iface_info: ::syscalls::values::NetworkInterface) -> Interface {
	let v4 = if iface_mgr.index() == 0 && false {
		iface_mgr.add_address(make_ipv4([10,0,0,2]), 24);
		iface_mgr.add_route(syscalls::values::NetworkRoute {
			addr_ty: syscalls::values::SocketAddressType::Ipv4 as u8,
			network: make_ipv4([0,0,0,0]).addr,
			gateway: make_ipv4([10,0,0,2]).addr,
			mask: 24,
		});
		Ipv4State::StaticConfigured
	}
	else {
		// Start a DHCP task, and send the required packets
		// - To do this, add a link-local address based on a crude hash of the MAC address
		let a_frag = {
			let mut h: u16 = 0;
			for b in iface_info.mac_addr {
				h = h.wrapping_mul(12347).wrapping_add(b as u16);
			}
			h
		};

		let [a1,a2] = a_frag.to_le_bytes();
		let addr = make_ipv4([169,254,a1,a2]);
		iface_mgr.add_address(addr, 0);

		match dhcp::Dhcp::new(&addr, &iface_info.mac_addr) {
		Ok(s) => Ipv4State::Dhcp(s),
		Err(()) => Ipv4State::Unconfigured,
		}
	};

	let v6 = {
		// All v6 interfaces get their link-local address
		let addr = make_ipv6_ll_mac(iface_info.mac_addr);
		iface_mgr.add_address(addr, 64);

		if false {
			Ipv6State::StaticConfigured
		}
		else {
			match ipv6_autoconf::State::new(&addr, &iface_info.mac_addr) {
			Ok(s) => Ipv6State::Autoconf(s),
			Err(()) => Ipv6State::Unconfigured,
			}
		}
	};

	::syscalls::kernel_log!("Iface up");
	Interface {
		info: iface_info,
		state_v4: v4,
		state_v6: v6
	}
}

trait DataParse {
	fn get(src: &mut &[u8]) -> Option<Self> where Self: Sized;
}
macro_rules! data_parse_for_prim {
	($t:ty) => {
		impl DataParse for $t {
			fn get(src: &mut &[u8]) -> Option<Self> {
				if src.len() < 1 {
					None
				}
				else {
					Some(<$t>::from_be_bytes(*crate::get_bytes(src)))
				}
			}
		}
	}
}
data_parse_for_prim! { u8 }
data_parse_for_prim! { u16 }
data_parse_for_prim! { u32 }

fn get_bytes<'a, const N: usize>(src: &mut &'a [u8]) -> &'a [u8; N] {
	use ::core::convert::TryInto;
	let v = src.split_at(N);
	*src = v.1;
	v.0.try_into().unwrap()
}
