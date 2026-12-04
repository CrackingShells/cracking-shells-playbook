# Probe P5: does any real actor rewrite an amendment or comment file under the same name? (observation)

Date: 2026-12-04

---
type: observation
topic: rdm_read_path_efficiency/leaves/probe_amendment_rewrites
spotted-during: probe P5 of the rdm-read-path measurement campaign (leaf `probe_amendment_rewrites`), run on the Mac and attacked by a verifier
date: 2026-12-04
domain: code
confidence: confirmed for the listed actors plus the verifier rows
urgency: medium
deferred-because: n/a, this is the leaf's own deliverable; it feeds `architecture_report`, which decides whether I10 narrows to checking append-only records by name (option A)
---

## Answer

With git's configuration ignored, merge, rebase, cherry-pick, checkout, stash and conflict resolution leave records whose bytes are the same on both sides byte-identical. Git does rewrite an existing record's bytes under its name when (a) `core.autocrlf=true` or a `.gitattributes` eol or clean/smudge filter converts it on a checkout, stash pop or renormalize, (b) a committed or hand edit is carried, reverted or discarded (checkout, merge, am, revert, `reset --hard`, `restore`), or (c) a same-name collision is resolved by `-X`, rerere or a person taking one side. Line-ending and whitespace changes leave the decoded value unchanged; a filter or edit that changes values does not.

Every count the verifier gave (the rewrite rows and the clean rows) was reproduced by the rerun below; none differs.

What it decides for I10 and option A:

| Change a real actor makes | Decoded value | Option A (check append-only records by name only) |
|:--|:--|:--|
| Line endings (`autocrlf=true`, `eol` attribute) or whitespace (an indent filter) | unchanged | holds: the decoder accepts CRLF and re-encodes the four-space indent, so the value and `rev` are the same (`crates/rdm-engine/tests/codec.rs:162-175`, the table rows for the four-space indent and for CRLF, exercised by `noncanonical_valid_input_reads_and_reencodes_canonically` at line 222) |
| A filter that changes values; a committed or hand edit that changes values, carried, reverted or discarded | changed | does not hold: the record keeps its name and a name check misses it |
| A same-name collision resolved by `-X theirs`, rerere or a person | changed | does not hold, but needs two writers to mint one name (synthetic here) |
| Delete and recreate with identical bytes (checkout round trip, rebase, stash pop, revert twice, sparse-checkout, `jq .`) | unchanged | holds for the value, but the inode changes, so the cache signature `(identity, mtime, size, ctime)` (`__design__/rdm/store.md` lines 359-362) sees a change that a content digest does not |

Those value-changing cases need the signature or a content check, or must be declared out of scope. That choice belongs to `architecture_report`, not to this probe.

## Method

Probe: `probes/amendment_rewrites/probe.py` (the first run is commit `b64d55f`, the extended run is the commit that records this report; the file is deleted in the step after, and stays in those commits). Campaign: `rdm-bench generate --nodes 160 --history 10` (written through the store; 1 600 amendments and 320 comments, 1 920 records), committed to a temporary repository, one fresh clone per actor. The records each branch appends (a new amendment and a new comment per node, and the node file rewritten, as the store does) are written by the probe in the store's layout, not by the store: the store has no command line, so the base campaign is store-written and the appended records imitate its format.

| item | value |
|:--|:--|
| machine | Mac15,7, Apple M3 Pro, macOS 26.6.2 (Darwin 25.6.0), APFS |
| git | 2.50.1 (Apple Git-155), `jq` jq-1.7.1-apple |

Two defects of the first run, both corrected here:
- Every git actor was run only where the record was byte-equal on both sides of the operation, so a record that differs between the two sides (a committed edit, a collision) was never exercised. The first run's seven clean rows were true but narrow.
- `GIT_CONFIG_GLOBAL=/dev/null` hid `core.autocrlf`, which is the Git for Windows default (`__design__/rdm/store.md` line 452). The probe still ignores the user's and the system's configuration so the Mac's own settings cannot leak in; each actor that needs a setting now sets it in the repository.

What a row holds. "Records" are the files under `_amendments/` and `_comments/`. "Rewritten (working tree)" is a name present before and after with different bytes; "Rewritten (HEAD blobs)" is the same over the blobs `git ls-tree -r HEAD` lists, hashed through `git cat-file --batch`, because `add --renormalize` changes HEAD blobs and leaves the working tree untouched. "Same bytes, new inode" counts records whose bytes are identical but whose inode changed: a delete-and-recreate is invisible to the digest and visible to the cache signature. The SHA-256 columns are the first 16 hex digits of one SHA-256 over the sorted `name hash` lines of the records present both before and after, so equal values mean every such file is byte-identical, each file's own digest having gone into it. "Before" is the state just before the act, "after" just after. The rewritten files are given in full below (the first five of each actor).

## Results

37 rows, one per actor.

| Actor | Condition | Records before | Records after | Rewritten (working tree) | Rewritten (HEAD blobs) | Same bytes, new inode | SHA-256 before (tree) | SHA-256 after (tree) | SHA-256 before (HEAD) | SHA-256 after (HEAD) |
|:--|:--|--:|--:|--:|--:|--:|:--|:--|:--|:--|
| merge | two branches append to different nodes; `git merge side` | 1922 | 1924 | 0 | 0 | 0 | `3fcd2c6a41c3c617` | `3fcd2c6a41c3c617` | `3fcd2c6a41c3c617` | `3fcd2c6a41c3c617` |
| rebase | same branches; `git rebase main` on side | 1922 | 1924 | 0 | 0 | 2 | `9bdb9da89a07b925` | `9bdb9da89a07b925` | `9bdb9da89a07b925` | `9bdb9da89a07b925` |
| cherry-pick | same branches; `git cherry-pick` of side's commit onto main | 1922 | 1924 | 0 | 0 | 0 | `d381a68d390ca93e` | `d381a68d390ca93e` | `d381a68d390ca93e` | `d381a68d390ca93e` |
| checkout | main, then a detached `HEAD~1`, then back to side | 1922 | 1922 | 0 | 0 | 2 | `6b9f5e643eea523f` | `6b9f5e643eea523f` | `6b9f5e643eea523f` | `6b9f5e643eea523f` |
| stash push/pop | dirty tree (untracked records, edited node); `stash push -u` then `pop` | 1922 | 1922 | 0 | 0 | 2 | `a271ad8d00775e91` | `a271ad8d00775e91` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |
| stash push/pop, edited record | tracked record hand edited; `stash push` then `pop` | 1920 | 1920 | 0 | 0 | 1 | `b66a01a29faaa825` | `b66a01a29faaa825` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |
| conflict resolution, node | both branches amend the same node; person keeps `--ours` for the node file | 1922 | 1924 | 0 | 0 | 0 | `2a7cf0dd4554f2b3` | `2a7cf0dd4554f2b3` | `2a7cf0dd4554f2b3` | `2a7cf0dd4554f2b3` |
| conflict resolution, same record name | both branches add a record under one name, different bytes; person takes `--theirs` | 1922 | 1923 | 1 | 1 | 0 | `8951b56244103eff` | `1208e2c86ae42a9a` | `8951b56244103eff` | `1208e2c86ae42a9a` |
| hand edit (positive control) | one amendment edited in place with a text editor's effect | 1920 | 1920 | 1 | 0 | 0 | `2f4b33f2c4904055` | `b66a01a29faaa825` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |
| autocrlf=true, checkout | LF records committed on side; `core.autocrlf=true`; `checkout main` then `checkout side` | 1922 | 1922 | 2 | 0 | 0 | `5c5825d4a39e9b25` | `b4c2977c4dcf3820` | `5c5825d4a39e9b25` | `5c5825d4a39e9b25` |
| autocrlf=true, stash | LF untracked records; `core.autocrlf=true`; `stash push -u` then `pop` | 1922 | 1922 | 2 | 0 | 0 | `2d50b25deee0da87` | `81fca2b098791c51` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |
| autocrlf=true, renormalize recipe | LF checkout; `core.autocrlf=true`; `git rm --cached -r . && git reset --hard` | 1920 | 1920 | 1920 | 0 | 0 | `2f4b33f2c4904055` | `78a8f80cb527672f` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |
| autocrlf=input, add --renormalize | committed CRLF records; `core.autocrlf=input`; `add --renormalize .` and commit | 1920 | 1920 | 0 | 1920 | 0 | `78a8f80cb527672f` | `78a8f80cb527672f` | `78a8f80cb527672f` | `2f4b33f2c4904055` |
| filter (indent), checkout | `*.json filter=pretty` (smudge 4 spaces, clean 2); `_amendments/` deleted, `checkout -- _amendments` | 1920 | 1920 | 1600 | 0 | 0 | `2f4b33f2c4904055` | `3f88f53701fafb7e` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |
| filter (indent), renormalize recipe | same filter; `git rm --cached -r . && git reset --hard` | 1920 | 1920 | 1920 | 0 | 0 | `2f4b33f2c4904055` | `0a9bdc7edaaf9e8d` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |
| filter (adds a field), renormalize recipe | smudge adds a `smudged` field (value-changing), clean removes it; renormalize recipe | 1920 | 1920 | 1920 | 0 | 0 | `2f4b33f2c4904055` | `3553074f3599e868` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |
| committed edit, checkout | hand edit committed on `fix`; `checkout fix` from main | 1920 | 1920 | 1 | 1 | 0 | `2f4b33f2c4904055` | `b66a01a29faaa825` | `2f4b33f2c4904055` | `b66a01a29faaa825` |
| committed edit, merge | same; `merge fix` into a diverged main | 1922 | 1922 | 1 | 1 | 0 | `24cd0ebe659aa6ec` | `14a595869acd4a2f` | `24cd0ebe659aa6ec` | `14a595869acd4a2f` |
| committed edit, am | same; `git am` of the format-patch onto main | 1920 | 1920 | 1 | 1 | 0 | `2f4b33f2c4904055` | `b66a01a29faaa825` | `2f4b33f2c4904055` | `b66a01a29faaa825` |
| committed edit, revert | on fix; `git revert HEAD` of the edit | 1920 | 1920 | 1 | 1 | 0 | `b66a01a29faaa825` | `2f4b33f2c4904055` | `b66a01a29faaa825` | `2f4b33f2c4904055` |
| committed edit, reset --hard past it | on fix; `git reset --hard HEAD~1` past the edit | 1920 | 1920 | 1 | 1 | 0 | `b66a01a29faaa825` | `2f4b33f2c4904055` | `b66a01a29faaa825` | `2f4b33f2c4904055` |
| discard hand edit, reset --hard | uncommitted hand edit; `git reset --hard` | 1920 | 1920 | 1 | 0 | 0 | `b66a01a29faaa825` | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |
| discard hand edit, restore | uncommitted hand edit; `git restore .` | 1920 | 1920 | 1 | 0 | 0 | `b66a01a29faaa825` | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |
| discard hand edit, checkout -- | uncommitted hand edit; `git checkout -- .` | 1920 | 1920 | 1 | 0 | 0 | `b66a01a29faaa825` | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |
| merge -X theirs | same record name, different bytes on both branches; `merge -X theirs` | 1922 | 1923 | 1 | 1 | 0 | `71cd735cce654d78` | `f19b84be1a6d6b1d` | `71cd735cce654d78` | `f19b84be1a6d6b1d` |
| merge -X ours | same; `merge -X ours` | 1922 | 1923 | 0 | 0 | 0 | `bbeaf8b90656b408` | `bbeaf8b90656b408` | `bbeaf8b90656b408` | `bbeaf8b90656b408` |
| rerere | a resolution (take theirs) recorded; the merge undone and redone, rerere replays it | 1922 | 1923 | 1 | 0 | 0 | `bf9d3b6a354403c4` | `79a540aae9527212` | `bf9d3b6a354403c4` | `bf9d3b6a354403c4` |
| autocrlf after LF checkout, checkout -- | `core.autocrlf=true` set after an LF checkout; `checkout -- .` | 1920 | 1920 | 0 | 0 | 0 | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |
| autocrlf after LF checkout, restore | same; `git restore .` | 1920 | 1920 | 0 | 0 | 0 | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |
| autocrlf after LF checkout, reset --hard | same; `git reset --hard` | 1920 | 1920 | 0 | 0 | 0 | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |
| eol=crlf attribute, reset --hard | `*.json eol=crlf` committed after an LF checkout; `git reset --hard` | 1920 | 1920 | 0 | 0 | 0 | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |
| text=auto, renormalize | `* text=auto` committed; `git add --renormalize .` | 1920 | 1920 | 0 | 0 | 0 | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |
| revert twice | an append commit reverted, then the revert reverted | 1922 | 1922 | 0 | 0 | 2 | `b06e8b11e4d37a52` | `b06e8b11e4d37a52` | `b06e8b11e4d37a52` | `b06e8b11e4d37a52` |
| apply --3way | a format-patch of side's append applied to main with `git apply --3way` | 1922 | 1924 | 0 | 0 | 0 | `12787b57be46a51b` | `12787b57be46a51b` | `12787b57be46a51b` | `12787b57be46a51b` |
| sparse-checkout | `sparse-checkout set nodes` then `disable` | 1920 | 1920 | 0 | 0 | 1920 | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |
| jq . | every record piped through `jq .` into a temp file and renamed over it | 1920 | 1920 | 0 | 0 | 1920 | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |
| gc --aggressive | `git gc --aggressive` | 1920 | 1920 | 0 | 0 | 0 | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` | `2f4b33f2c4904055` |

Rewritten files, with their full digests (the first five of each actor):

| Actor | File | SHA-256 before | SHA-256 after |
|:--|:--|:--|:--|
| conflict resolution, same record name | _amendments/01W63FZJXB0Y7KBRP2PP0E2E9F.json | `c6604cc3c4992cee0c59126aaa517238e8ff81dd3cad0de492e088e3be6c646b` | `6e71620e7bd695940f69b62cd16a17d8a5b388109358dfe337d0dd253a834599` |
| hand edit (positive control) | _amendments/01M8Z5KPVGB974GAMB6HJJ79CS.json | `94e62c50cd9a260e8193824073f526b795b581db02091f67aecc6c20ad0b1e54` | `add657c260eddc7022e850470bf2ab69d9b07f076e565374bebdb1caa3014bd6` |
| autocrlf=true, checkout | _amendments/01X2FSHSKVQ3TSB34S151RJ7TV.json | `2dcfb653d1539c12a54ad673558e0fe534cfcb9846743054cf05a617501a04fd` | `064270f74c018098beba260a08f2ab3f5f4a716be73ea4ff8c1955bb97514e99` |
| autocrlf=true, checkout | _comments/01FBREP455BV08BJTA50TN5Z5Q.json | `33c97394a1ee3f3f494195ccc3be8cea7d4249dc7cce0f7e9324591f141ff256` | `0b8ab1f83285fe6b7b769ac0d17b04f8264a7469e2a390bea63c22de9abc830e` |
| autocrlf=true, stash | _amendments/01BTQBXGV97JPQT9J5KZWBJ5V1.json | `efc7447242341652bf7cbf5936f6138955daa9f393d00a0ed68d64e32c6ffc1d` | `6f031a61737b2dc0e48f5c6b56bc4efcb9a7f5465e98ec72632dc8f6858115df` |
| autocrlf=true, stash | _comments/01GRF802MNF1801S61GRGP932V.json | `7c27a652260a12d4f8d4e03e3c20fb7c59ddd578c221ffac419de626f7e8a9fd` | `b394a239dd158d08bd94cf60d60a452e22cdf5d246b1fe1673c11843250bb4c8` |
| autocrlf=true, renormalize recipe | _amendments/01M8Z5KJYG6T3YAXZ105KVVQQM.json | `0f26bd97d69880dbce283d69934c3362dddb0bbe638ca8030abb1f65a0b2bc13` | `228145343723f825cbd4317eaac552371d422bd9221a28c438fd057aad61f430` |
| autocrlf=true, renormalize recipe | _amendments/01M8Z5KPVGB974GAMB6HJJ79CS.json | `94e62c50cd9a260e8193824073f526b795b581db02091f67aecc6c20ad0b1e54` | `ffc4515edb91955622ced5c740ec44350512babcae4fd443145717ad28a82743` |
| autocrlf=true, renormalize recipe | _amendments/01M8Z5KTRGAYES59V0GSG0VHGF.json | `8ddaf0d4075ac8a3fa3fc8c034b66c9d743e9eb846e7f9e549a9b7d0c2bc4b9c` | `4a4af359f20e9297c2833f9096f747e1a25300bf46598380abae5217424c7c45` |
| autocrlf=true, renormalize recipe | _amendments/01M8Z5KYNGX7P5P4B1ZVCAG70Z.json | `5285f42a392ad01312b2137f887e41c53d5976675f2528ee725ca4fa1a43ee81` | `6518b7b865126abfcd4688eebaa1959935a4825416727dba093063f6cdfcee1e` |
| autocrlf=true, renormalize recipe | _amendments/01M8Z5M5G8JVVHGNMS5AVZF2X1.json | `a4ab4687be243ad5d3ef8ef83adb5c89a58f0e947e2e4b7338ac374cd6badf14` | `ed4b1e42015729bb4a7a279009c1bb8cc6be4dba7f9255ec631de3f00d13fab6` |
| filter (indent), checkout | _amendments/01M8Z5KJYG6T3YAXZ105KVVQQM.json | `0f26bd97d69880dbce283d69934c3362dddb0bbe638ca8030abb1f65a0b2bc13` | `2502308cc27c35efbee1830c22506dd70f8c234e37875a1fa9c83110e1be6fc0` |
| filter (indent), checkout | _amendments/01M8Z5KPVGB974GAMB6HJJ79CS.json | `94e62c50cd9a260e8193824073f526b795b581db02091f67aecc6c20ad0b1e54` | `5b4be69ebc2c95867c27385396ff5dd817dc57ed458eb58d8a2ded6cc705b4d6` |
| filter (indent), checkout | _amendments/01M8Z5KTRGAYES59V0GSG0VHGF.json | `8ddaf0d4075ac8a3fa3fc8c034b66c9d743e9eb846e7f9e549a9b7d0c2bc4b9c` | `b92cd4eb2bc54d7bb77c752f88dac87320ae07beef276fd98bd98c452f6064d0` |
| filter (indent), checkout | _amendments/01M8Z5KYNGX7P5P4B1ZVCAG70Z.json | `5285f42a392ad01312b2137f887e41c53d5976675f2528ee725ca4fa1a43ee81` | `abeafe3ed7bf827fb2b78aab6c8c1ffd36ad9df1ca2461f011994ea060d371d1` |
| filter (indent), checkout | _amendments/01M8Z5M5G8JVVHGNMS5AVZF2X1.json | `a4ab4687be243ad5d3ef8ef83adb5c89a58f0e947e2e4b7338ac374cd6badf14` | `a759f6e3f0cf708ae7a5305e407cf5202846310d2c9dc5cc56f376599c8df654` |
| filter (indent), renormalize recipe | _amendments/01M8Z5KJYG6T3YAXZ105KVVQQM.json | `0f26bd97d69880dbce283d69934c3362dddb0bbe638ca8030abb1f65a0b2bc13` | `2502308cc27c35efbee1830c22506dd70f8c234e37875a1fa9c83110e1be6fc0` |
| filter (indent), renormalize recipe | _amendments/01M8Z5KPVGB974GAMB6HJJ79CS.json | `94e62c50cd9a260e8193824073f526b795b581db02091f67aecc6c20ad0b1e54` | `5b4be69ebc2c95867c27385396ff5dd817dc57ed458eb58d8a2ded6cc705b4d6` |
| filter (indent), renormalize recipe | _amendments/01M8Z5KTRGAYES59V0GSG0VHGF.json | `8ddaf0d4075ac8a3fa3fc8c034b66c9d743e9eb846e7f9e549a9b7d0c2bc4b9c` | `b92cd4eb2bc54d7bb77c752f88dac87320ae07beef276fd98bd98c452f6064d0` |
| filter (indent), renormalize recipe | _amendments/01M8Z5KYNGX7P5P4B1ZVCAG70Z.json | `5285f42a392ad01312b2137f887e41c53d5976675f2528ee725ca4fa1a43ee81` | `abeafe3ed7bf827fb2b78aab6c8c1ffd36ad9df1ca2461f011994ea060d371d1` |
| filter (indent), renormalize recipe | _amendments/01M8Z5M5G8JVVHGNMS5AVZF2X1.json | `a4ab4687be243ad5d3ef8ef83adb5c89a58f0e947e2e4b7338ac374cd6badf14` | `a759f6e3f0cf708ae7a5305e407cf5202846310d2c9dc5cc56f376599c8df654` |
| filter (adds a field), renormalize recipe | _amendments/01M8Z5KJYG6T3YAXZ105KVVQQM.json | `0f26bd97d69880dbce283d69934c3362dddb0bbe638ca8030abb1f65a0b2bc13` | `e155627dfcb6b546fadbbd4e4637fffaa48bb223e3ed681d9dcec3b81ce65a7e` |
| filter (adds a field), renormalize recipe | _amendments/01M8Z5KPVGB974GAMB6HJJ79CS.json | `94e62c50cd9a260e8193824073f526b795b581db02091f67aecc6c20ad0b1e54` | `8c8ba86c435b34e15aa54c041623116e309c81c50f9537e080026c042cec32fe` |
| filter (adds a field), renormalize recipe | _amendments/01M8Z5KTRGAYES59V0GSG0VHGF.json | `8ddaf0d4075ac8a3fa3fc8c034b66c9d743e9eb846e7f9e549a9b7d0c2bc4b9c` | `3f587c509e0351909a8ebfed5533ebad04f14f1f58c32a425893698c9246a910` |
| filter (adds a field), renormalize recipe | _amendments/01M8Z5KYNGX7P5P4B1ZVCAG70Z.json | `5285f42a392ad01312b2137f887e41c53d5976675f2528ee725ca4fa1a43ee81` | `b39cf58dc08c82b0972404cc409eeb17b9c3397af13668adbcee54efce9e2894` |
| filter (adds a field), renormalize recipe | _amendments/01M8Z5M5G8JVVHGNMS5AVZF2X1.json | `a4ab4687be243ad5d3ef8ef83adb5c89a58f0e947e2e4b7338ac374cd6badf14` | `e629841c5e3c46138bd8660184b838adc998dc1cea7e6c5f249f5b023f5c83d2` |
| committed edit, checkout | _amendments/01M8Z5KPVGB974GAMB6HJJ79CS.json | `94e62c50cd9a260e8193824073f526b795b581db02091f67aecc6c20ad0b1e54` | `add657c260eddc7022e850470bf2ab69d9b07f076e565374bebdb1caa3014bd6` |
| committed edit, merge | _amendments/01M8Z5KPVGB974GAMB6HJJ79CS.json | `94e62c50cd9a260e8193824073f526b795b581db02091f67aecc6c20ad0b1e54` | `add657c260eddc7022e850470bf2ab69d9b07f076e565374bebdb1caa3014bd6` |
| committed edit, am | _amendments/01M8Z5KPVGB974GAMB6HJJ79CS.json | `94e62c50cd9a260e8193824073f526b795b581db02091f67aecc6c20ad0b1e54` | `add657c260eddc7022e850470bf2ab69d9b07f076e565374bebdb1caa3014bd6` |
| committed edit, revert | _amendments/01M8Z5KPVGB974GAMB6HJJ79CS.json | `add657c260eddc7022e850470bf2ab69d9b07f076e565374bebdb1caa3014bd6` | `94e62c50cd9a260e8193824073f526b795b581db02091f67aecc6c20ad0b1e54` |
| committed edit, reset --hard past it | _amendments/01M8Z5KPVGB974GAMB6HJJ79CS.json | `add657c260eddc7022e850470bf2ab69d9b07f076e565374bebdb1caa3014bd6` | `94e62c50cd9a260e8193824073f526b795b581db02091f67aecc6c20ad0b1e54` |
| discard hand edit, reset --hard | _amendments/01M8Z5KPVGB974GAMB6HJJ79CS.json | `add657c260eddc7022e850470bf2ab69d9b07f076e565374bebdb1caa3014bd6` | `94e62c50cd9a260e8193824073f526b795b581db02091f67aecc6c20ad0b1e54` |
| discard hand edit, restore | _amendments/01M8Z5KPVGB974GAMB6HJJ79CS.json | `add657c260eddc7022e850470bf2ab69d9b07f076e565374bebdb1caa3014bd6` | `94e62c50cd9a260e8193824073f526b795b581db02091f67aecc6c20ad0b1e54` |
| discard hand edit, checkout -- | _amendments/01M8Z5KPVGB974GAMB6HJJ79CS.json | `add657c260eddc7022e850470bf2ab69d9b07f076e565374bebdb1caa3014bd6` | `94e62c50cd9a260e8193824073f526b795b581db02091f67aecc6c20ad0b1e54` |
| merge -X theirs | _amendments/01KCVX5EFZCJV7ZKSK9T90J3X1.json | `31b73a415674c819abe5d6a9aaf8377e65631db0ad558c77ca08db957e9676bd` | `fb45353773fba9d1ec1483eceae4143fae3e43039a538afda22013e64dcf111e` |
| rerere | _amendments/01V3TM132DS34VPQ9RXJ9K31VX.json | `724e34f179dca6d6fc637da22fe8b2c82cdeb6ac3fa73656ccd888c64112af2d` | `29dd55674ac1ce152cb54f9213b84c9c13de1666e8d2733e416cc588c6b1cfc6` |


Reading the table:
- The first nine rows are the first run, unchanged in their counts. The tenth to thirty-seventh are the verifier's actors, rerun with the same script.
- Of the first run's nine rows, seven show no rewrite; the two that do are the hand edit and the same-name collision (a person taking one side).
- `autocrlf=true` rewrites the records that git writes to the working tree (the checkout and the stash pop wrote the two new records as CRLF) and, in the renormalize recipe, all 1 920. With `autocrlf` set after an LF checkout, `checkout -- .`, `restore .` and `reset --hard` leave the files alone, because stat-clean files are skipped; the same holds for a committed `eol=crlf` and `reset --hard`.
- `autocrlf=input` with `add --renormalize` changes all 1 920 HEAD blobs and no working-tree file.
- The indent filter rewrites 1 600 records on a checkout of `_amendments/` and 1 920 on the renormalize recipe; the value-changing filter rewrites 1 920 and changes the decoded value.
- `merge -X theirs` and rerere rewrite the colliding record; `-X ours` does not. In the rerere row the HEAD blob is unchanged because the merge is left uncommitted.
- A committed edit is carried by checkout, merge and `am` (the edit appears), and removed by revert and `reset --hard` past it (the original returns): one record each. Discarding an uncommitted edit with `reset --hard`, `restore .` or `checkout -- .` rewrites it back, one record each.
- Revert twice, `apply --3way`, `gc --aggressive`, `text=auto` renormalize and `jq .` change no byte. Revert twice, sparse-checkout and `jq .` give new inodes (2, 1 920 and 1 920 records); `text=auto` renormalize and `gc` do not. The verifier expected new inodes after `text=auto` renormalize; this run saw none (0), and keeps its measured number. The checkout round trip, the rebase and the stash pops also recreate records (2, 2 and 2 or 1) with the same bytes.
- The hand edit is the positive control: the probe does see a rewrite when one happens.
- The same-name collision is synthetic (two ULIDs equal by construction, different bytes). Git itself wrote nothing in that row.

## Actors not run

| Actor | Reason |
|:--|:--|
| Prettier, editor on save | `npx --no-install prettier` is not available offline here (it would have to download `prettier@3.10.2`), and the brief forbids the download. A formatter is the same case as the indent filter and `jq .`: a whole-file rewrite, whose effect on the decoded value depends on the formatter |
| Dropbox, iCloud | Not run. The verifier's reasoning: a conflict copy is a new name, and a rematerialisation keeps the bytes but changes the inode and ctime, as in the new-inode rows |
| Submodule, subtree | Not run. Same reasoning: they move files by name and keep the bytes |

## Actors added by the verifier

Rows 10 to 37 above: `autocrlf` (checkout, stash, renormalize recipe, `input` with `--renormalize`, set after an LF checkout), `.gitattributes` (an indent filter, a value-changing filter, `eol=crlf`, `text=auto`), committed and hand edits (checkout, merge, `am`, revert, `reset --hard`, `restore`, `checkout --`), `merge -X theirs` and `-X ours`, rerere, revert twice, `apply --3way`, sparse-checkout, `jq .` and `gc --aggressive`.

The file `probes/notifications/README.md` belongs to P6 and is not in this leaf's diff against `feat/rdm-read-path`; its globs in `owned_paths.toml` are `probes/amendment_rewrites/**` and this report directory only.
