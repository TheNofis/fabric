#!/bin/sh
# SSH_ASKPASS: the passphrase / yes-no prompts of ssh, ssh-add and git open the shell's auth dialog.
exec "$HOME/.config/fabric/rust/target/release/fabric-shell" askpass "$@"
