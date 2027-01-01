> Applies to Fio 4.0.

# Networking

*New in 4.0.* Fio can connect up to 8 machines, over the Internet or on your own network, and they play one match together: bots, monsters, props and all are the same for everybody. Open it with **Tools > Networking**; a game can open it from its own menu.

## A match with a friend on the same Wi-Fi

You both need the same version of Fio, and the same `packages/Multiplayer.fiopak`. Windows, Mac and Linux can play together.

**The one who hosts:**

1. Start Fio, then **More options > Start Multiplayer**. (Or double-click `packages/Multiplayer.fiopak`.)
2. **START**. Put **GAME** on **LOCAL**, leave **PLAYERS HERE** at 1 (2 is split screen), and choose mode, arena and bots.
3. **CHOOSE YOUR FIGHTER**. Fio asks **Use the network?**: press **Allow**. The Networking window opens, and says **Hosting**.
4. Wait until your friend is in the list under **Connected machines**. Then press **Continue**.
5. Choose your fighter, and press **PLAY**.

Your name is in the Networking window under **Host a game**: open it with **Tools > Networking** before you host, and type **Your name**. You can host from there as well: choose **Local** and press **Host a game**.

**The one who joins:**

1. Start Multiplayer too, and press **JOIN** in its menu. In the editor it is **Tools > Networking**: you need not open Multiplayer first.
2. The game is under **Games on this network** after a few seconds. Click it.
3. Fio asks who you are: type **Your name**, choose **Your character**, and press **Join the game**. It remembers both for the next time.
4. That is all. The host's game opens by itself, and you read **Waiting for the host** until the match begins.

The match is the host's: only they choose it, begin it again or change the arena. Who joins has their own scores (**Tab**), their own Escape menu, and can leave and come back at any time.

### Let Fio through

- **Windows** asks once whether Fio may use the network. Tick **Private networks** and allow it. If you said no: **Windows Security > Firewall & network protection > Allow an app through firewall**, and tick Fio under **Private**. The Wi-Fi itself must be set to **Private network** in Windows' network settings.
- **macOS** asks whether Fio may **find devices on local networks**. Allow it. If you said no: **System Settings > Privacy & Security > Local Network**, and turn Fio on. If the Mac's firewall is on, it also asks about incoming connections: allow them.

### It does not show up

1. Are both on the same network? A **guest Wi-Fi** often keeps its machines apart, and so does a VPN. Use the main Wi-Fi, or a phone's hotspot.
2. Type the address instead. The host reads it in the Networking window, such as `192.168.1.20:39750`; the other types it under **Join a friend** and presses **Join**.
3. If that does not work either, a firewall is in the way: see above. Fio uses **UDP port 39750**, or one of the next three when that is taken.
4. If you are sent away with "differs from the Host's", you do not have the same file: copy the host's `Multiplayer.fiopak` over yours.

## With a friend, over the Internet

1. The **HOST** presses **Host a game** with **Internet** chosen, and gets a code such as `7K2QD-M4XA9-0RT3V`. HOST codes are orange.
2. The **HOST** communicates their code to the **CLIENT**, who types it and presses **Join**, then says who they are: a name and a character.
3. If that does not bring them in, the **CLIENT** communicates their own code to the **HOST**, who types it under **Let a friend in**. CLIENT codes are green.

**Ask my router to open it (UPnP)** saves step 3 with most routers. **New code** makes the old one worthless; whoever is in stays in.

## On your own network

Choose **Local**. The game shows by itself under **Games on this network**, and nobody needs a code. You can also type an address, such as `192.168.1.20:39750`. Step by step: [above](#a-match-with-a-friend-on-the-same-wi-fi).

## Who is connected

The list shows each machine's name, address and ping. The host can press **Remove** to send one away. **Stop hosting** ends it for all. **Continue** closes the window and keeps the connection.

## A map of your own, or DM_Space

All can play any map the host has. Example: the host opens `DM_Space` in the editor, hosts from **Tools > Networking**, and presses **Play**. Everybody who is in plays it with them, bots and all. They need the map's file too: `DM_Space` comes with Fio, so they have it.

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
- Barrels, boxes and everything else that is pushed about is where the host has it, on all machines. If something got out of step on one of them, it is put right within a second or two, and the match goes on.
- A code holds your address on the Internet, so give it only to people you trust.
- What goes between the machines is not encrypted.
- To learn your address on the Internet, Fio asks a public server (`stun.l.google.com`), only when you use the Internet.
- All machines need the same version of Fio, of the map and of the game package.
- The port is 39750, or the next free one. You can choose another.
