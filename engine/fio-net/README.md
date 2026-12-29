# fio-net

Play with other machines. A host opens a party and gets a friend code; whoever types it is in. After Miniwind's
`game/multiplayer`, by the same author; the code is written the same way, and says which of the two it is for.

Nothing is sent, and no port is open, until somebody hosts, joins, or looks for games on their own network.

## Modules in `src/`

- `code.rs`: friend codes and reply codes, typed addresses, and which addresses are of one's own network.
- `udp.rs`: messages between machines, whole, in order and once, over one UDP socket that gets through home routers.
- `stun.rs`: the address by which the Internet sees that socket.
- `upnp.rs`: the port opened at the router, and closed again.
- `party.rs`: who is in: looking on one's own network, letting in, sending away, the list of machines, what the others are told. Whoever
  comes must have the same map and game package as the host (`Do::Same`), and all who are in are asked before another is played
  (`Do::Ask`). What has to be compared is a mark; working it out is left to whoever uses this crate.
- `lib.rs`: `Net`, the party on a thread of its own.

What goes between the machines is not encrypted. The code is what keeps others out. The host's address on the Internet is asked of a public
STUN server (`stun::SERVER`), only while hosting or joining over the Internet.
