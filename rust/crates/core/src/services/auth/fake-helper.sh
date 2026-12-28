#!/bin/sh
# Stands in for polkit-agent-helper-1 in the tests. The cookie picks the scene, the right password is "right".
read -r cookie
[ $# = 1 ] || exit 3
case $cookie in
    locked) printf '%s\n' 'PAM_ERROR_MSG The account is locked' FAILURE; exit 1 ;;
    finger) echo 'PAM_TEXT_INFO Place your finger on the reader'; exec sleep 60 ;;
    who) printf '%s\n' "PAM_PROMPT_ECHO_ON Code of $1" ;;
    *) printf '%s\n' 'PAM_PROMPT_ECHO_OFF \320\237\320\260\321\200\320\276\320\273\321\214: ' ;;
esac
read -r answer || exit 1
if [ "$answer" = right ]; then echo SUCCESS; else echo FAILURE; exit 2; fi
