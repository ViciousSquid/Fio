# Networking

*New in 4.0.* Fio can connect up to 8 machines, over the Internet or on your own network. Open it with **Tools > Networking**; a game can open it from its own menu.

> This Fio connects the machines. Playing one match together over the connection is still to come.

## With a friend, over the Internet

1. The **HOST** presses **Host a game** with **Internet** chosen, and gets a code such as `7K2QD-M4XA9-0RT3V`. HOST codes are orange.
2. The **HOST** communicates their code to the **CLIENT**, who types it and presses **Connect**.
3. If that does not bring them in, the **CLIENT** communicates their own code to the **HOST**, who types it under **Let a friend in**. CLIENT codes are green.

**Ask my router to open it (UPnP)** saves step 3 with most routers. **New code** makes the old one worthless; whoever is in stays in.

## On your own network

Choose **Local**. The game shows by itself under **Games on this network**, and nobody needs a code. You can also type an address, such as `192.168.1.20:39750`.

## Who is connected

The list shows each machine's name, address and ping. The host can press **Remove** to send one away. **Stop hosting** ends it for all. **Continue** closes the window and keeps the connection.

## The same map for all

Everybody must have the same version of the map that the host plays, and of the game package. Fio looks at what is in them. A map that was only saved again is still the same.

- **Who comes** is asked first. With another version they are not let in: "Your copy of 'DM_Overgrown' differs from the Host's and was refused". Without the map: "You do not have 'DM_Overgrown', which the Host is playing".
- **When the host presses Play** or goes to another map, everybody who is in is asked again. If somebody has not the same, it does not start, and the host reads who: "Ben's copy of 'DM_Overgrown' differs from yours and was refused". They stay connected.
- **What to do:** the host gives them the map's file, for their `maps` folder, or presses **Remove**. Then the host presses **Play** again.

The map of the host is as it is in the editor, unsaved changes too. So save it before you give the file away. If the host starts hosting while such a map is being played, nobody can come in until Play has stopped once.

## Games that ask for it

A game in a `.fiopak` cannot open a connection itself. A button on its GUI can ask, by its **Player's option**: `networking`, `host local`, `host internet` or `join`. Example: a HOST button with `host internet`. Fio then asks the player, who can allow it once or always. [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor#the-players-own-settings)

## Good to know

- Nothing is sent and no port is open until you host, join or look for games.
- A code holds your address on the Internet, so give it only to people you trust.
- What goes between the machines is not encrypted.
- To learn your address on the Internet, Fio asks a public server (`stun.l.google.com`), only when you use the Internet.
- All machines need the same version of Fio, of the map and of the game package.
- The port is 39750, or the next free one. You can choose another.
