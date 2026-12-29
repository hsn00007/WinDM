# Third-party code with WinDM changes

- `librqbit-tracker-comms/` — librqbit-tracker-comms 9.1.0 from crates.io (https://github.com/ikatson/rqbit,
  Apache-2.0), used through `[patch.crates-io]` in the root `Cargo.toml`. One change, in
  `src/tracker_comms_udp.rs` (`UdpTrackerClient::new`): when the IPv6 socket can't be opened (a Linux PC with IPv6
  switched off), it opens an IPv4 one instead of failing, which stopped the whole torrent engine. When librqbit is
  updated, copy the new version here and make the same change again (or drop this folder once librqbit does it).
