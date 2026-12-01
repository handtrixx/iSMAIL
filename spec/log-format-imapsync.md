# imapsync 2.326 transcript format (ground truth for ismail log parity)

Captured 2026-12-01 from a live `--dry --nolog` production run (Gmail -> Stalwart,
the exact four production command lines, secrets masked). This is the structure
ismail's output must reproduce. **Parity = identical structure, keys and counts**;
volatile values (timestamps, PID, IPs, RAM/load numbers, server capability
strings, server banners) legitimately differ - they describe the environment.

Sections in order (each `##` block is one output section):

## Preamble
```
Here is <tool> <ver> <path> on host <hostname>, a linux system with <X/Y free GiB of RAM, ...>
with Perl 5.40.1 and Mail::IMAPClient 3.43          # perl module line: imapsync only
Transfer started at Tuesday 01 December 2026-12-01 10:36:29 +0000 UTC
PID is 860 my PPID is 0
No log file because of option --nolog                # or: Logging to file <path>...
Load is ...                                          # volatile
Real user id is nobody (uid 65534)                   # from prod container context
$RCSfile: imapsync,v $ $Revision: 2.326 $ $Date: ...
Command line used, run by /usr/bin/perl:
<full argv, password MASKED by caller? NO - imapsync echoes the real password!>
Current directory is <cwd>
Temp directory is /var/tmp//tmp ( to change it use --tmpdir dirpath )
Logging is off. To turn on logging, use --log
PID file is ... / Writing my PID ...
Modules version list ( use --no-modulesversion to turn off printing this Perl modules list ):
<module table>                                        # perl-specific; ismail prints its own list
```

## Config echoes
```
Info: will resync flags for already transferred messages. Use --noresyncflags to not resync flags.
SSL debug mode level is --debugssl 1 (can be set from 0 ... 4)
Host1: SSL default mode is like --sslargs1 "SSL_verify_mode=0", ... do not check the server certificate.
Host1: Use --sslargs1 SSL_verify_mode=1 to have SSL_VERIFY_PEER, ...
(same for Host2)
Info: turning on --expunge1 because --delete1 --noexpunge1 is very dangerous on the second run.
Info: if expunging after each message slows down too much the sync then use --noexpungeaftereach ...
Info: turned ON syncinternaldates, will set the internal dates (arrival dates) on host2 same as host1.
Host1: will try to use LOGIN authentication on host1
Host1: imap connection timeout is 120 seconds
Host1: imap connection keepalive is on on host1. Use --nokeepalive1 to disable it.
Host1: IMAP server [host] port [993] user [user]
Host2: IMAP server [host] port [993] user [user]
```

## Connect + authenticate (per side)
```
HostN: connecting and login on hostN [host] port [p] with user [u]
HostN IP address: <ip> Local IP address: <ip>
HostN banner: <raw greeting line>
HostN capability before authentication: <caps>
HostN: success login on [host] with user [u] auth [LOGIN] or [LOGIN]
HostN Buffer I/O: 4096
HostN: state Authenticated
HostN capability once authenticated: <caps>
HostN: found ID capability. Sending/receiving ID, presented in raw IMAP for now.
In order to avoid sending/receiving ID, use option --noid
Sending: <tag> ID ("name" "imapsync" "version" "2.326" ... "side" "hostN")
Sent NNN bytes
Read:   <raw untagged + tagged reply, tab-indented, continuation lines prefixed by 3 spaces>
HostN: Compression is off. Use --compressN to allow compression on hostN
Host2: QUOTA capability found, presented in raw IMAP on next lines
Sending: <tag> GETQUOTAROOT INBOX ... Read: ...
Host2: Quota current storage is 0 bytes. Limit is 0 bytes. So 0 % full
```

## Folder discovery
```
Host1: found <n> folders.
Host1: guessing separator from folder listing: [/]
Host1: separator given by NAMESPACE: [/]        (+ prefix lines)
Host1: Checking wanted folders are selectable. Use --nocheckselectable to avoid this check.
Turned on automapping folders ( use --noautomap to turn off automapping )
HostN: special <folder padded> = \Flag        # one per special-use folder
(blank line between Host1 and Host2 specials; "already assigned" notes for dupes)
++++ Listing folders
All foldernames are presented between brackets ... (fixed explanation text)
HostN: folders list (first the raw imap format then the [X] = [Y]):
<raw LIST response lines + "<tag> OK ...">
[decoded folder list, [X] = [Y] when non-ASCII]
Folders in host2 not in host1:
[per line]
Folders mapping from --automap feature (use --f1f2 to override any mapping, or --noautomap):
[<f1 padded to 38>] -> [<f2 padded>]          # = [Y] form for non-ASCII
Checking SEARCH ALL works on both accounts. To avoid that check, use --nochecknoabletosearch
HostN: checking if SEARCH ALL works on INBOX
HostN: folder [INBOX] has <n> messages mentioned by SELECT
HostN: folder [INBOX] has <n> messages found by SEARCH ALL
HostN: folder [INBOX] has the same messages count (<n>) by SELECT and SEARCH ALL
Good! SEARCH ALL works on both accounts.
```

## Per-folder loop
```
++++ Looping on each one of <N> folders to sync
Folder   <i>/<N> [<f1 padded to 37 chars incl brackets>] -> [<f2 padded>]
Host1: folder [<f1>] has <n> messages in total (mentioned by SELECT)
Host2: folder [<f2>] has <n> messages in total (mentioned by SELECT)
Host2: folder [<f2>] permanentflags: <flags>
Host1: Expunging [<f1>] 	(not really since --dry mode)
Host1: folder [<f1>] considering <n> messages
Host2: folder [<f2>] considering <n> messages
Host1: folder [<f1>] selected <n> messages, duplicates <n>
Host2: folder [<f2>] selected <n> messages, duplicates <n>
Host1: Expunging folder [<f1>] 	(not really since --dry mode)
```
Per-message lines: `Copy #<n> from <f1> (UID <uid>) to <f2>` (both modes; dry appends
"(not really in --dry mode)"-style notes on action lines, e.g. `Host1: Deleted <...>
(not really since --dry mode)`).

## Statistics (fixed 40-char key column + ` : ` + value)
```
++++ End looping on each folder
++++ Statistics
Transfer started on                     : <long date>
Transfer ended on                       : <long date>
Transfer time                           : <x.x sec>
Folders synced                          : 5/5 synced
Folders deleted on host2                : 0 	(not really since --dry mode)
Messages transferred                    : 0 	(could be 0 without --dry mode)
Messages skipped                        : 0
Messages found duplicate on host1       : 0
Messages found duplicate on host2       : 38
Messages found crossduplicate on host2  : 0
Messages void (noheader) on host1       : 0  
Messages void (noheader) on host2       : 8
Messages found in host1 not in host2    : 0 messages
Messages found in host2 not in host1    : 6590 messages
Messages deleted on host1               : 0
Messages deleted on host2               : 0
Total bytes transferred                 : 0 (0.000 KiB)
Total bytes skipped                     : 0 (0.000 KiB)
Message rate                            : 0.0 messages/s
Average bandwidth rate                  : 0.0 KiB/s
Reconnections to host1                  : 0
Reconnections to host2                  : 0
Memory consumption at the end           : ...
Load end is                             : ...
CPU time and %cpu                       : ...
Biggest message transferred             : 0 bytes (0.000 KiB)
Memory/biggest message ratio            : NA
The sync is not strict, there are 6590 among 6590 identified messages in host2 that are not on host1. Use --delete2 and sync again to delete them and have a strict sync.
Detected 0 errors
```

## Exit
```
Check if a new imapsync release is available by adding --releasecheck   # unless --noreleasecheck
Exiting with return value 0 (EX_OK: successful termination) 0/50 nb_errors/max_errors PID <n>
Removing pidfile ...
No log file because of option --nolog
```

Note: imapsync echoes the real password in the Command line used line; ismail
MUST NOT (deliberate deviation, documented). Parity diff normalizes: timestamps,
PID, IPs, RAM/load/CPU numbers, capability strings, banners, byte counters in
raw-IMAP echoes, and the password field.
