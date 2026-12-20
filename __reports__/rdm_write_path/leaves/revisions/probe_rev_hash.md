# Probe: the revision hash (D3, W5)

**So what.** The modular sum is used, as W5 decided. One `add` or `sub` costs 136 ns, 64 times less than LtHash's 8.7 us, and an accumulator is 32 bytes, 64 times smaller than LtHash's 2 KiB. A write touching depth d pays one line hash plus d 256-bit additions. Revisions are truncated to 64 bits either way, so the accidental collision margin is the same for both.

## Question
Cost per `add` and per `sub` at 16k, and accumulator size, for a 256-bit modular sum of SHA-256 line hashes and for LtHash (1024 lanes of 16 bits), each truncated to 64 bits.

## Setup
Mac (Darwin 25.6, release build, `sha2` 0.10.9), single thread, 16,000 distinct lines `<id> <rev>\n` of the store's size, 200,000 operations per modular-sum cell and 20,000 per LtHash cell, mean ns per operation. Each operation includes hashing its line. LtHash's 2 KiB element hash is SHA-256 in counter mode (64 blocks); this is what dominates it, and a BLAKE2xb extension would be cheaper but not 64 times cheaper.

## Result
| | accumulator | `add` | `sub` | 16k directory accumulators |
|:--|--:|--:|--:|--:|
| modular sum, 256 bit | 32 B | 135.9 ns | 137.4 ns | 500 KiB |
| LtHash, 1024 x 16 bit | 2048 B | 8711 ns | 8679 ns | 32 MB |

Balanced add and sub returned each accumulator to zero.

At d = 6 a rev change costs one `sub` and one `add` of a line hash plus 2 x 7 limb additions: about 0.3 us for the modular sum.

## Collision margin at 64 bits
The revision keeps 64 bits of either sum, so P(two distinct states collide) is 2^-64 for both. Over 2^24 distinct states ever compared it is 7.6e-6 (birthday bound). Wagner's generalised birthday attack on a modular sum matters only against an adversary choosing the lines; the decision rule of R01 8.3 keeps the modular sum unless that is required.

## Decision
Modular sum. The probe code (`probes/rev_hash/`) is deleted in the same commit.
