---
id: 01MB8R6SVZB57QKVAYCWCGBMYP
kind: gotcha
title: 'Tests that write a script and then exec it fail now and then with ETXTBSY under parallel tests: write it from a child sh'
about:
- crates/jg-cli/src/**
links: []
supersedes: []
by:
  agent: a114
  task: machine-install-remote
  branch: master
created: 2027-01-01T13:49:39Z
---

If a test thread forks (Command::spawn) while another thread holds a write fd to a script, the child inherits that fd and exec of the script fails with 'Text file busy'. remote/install/tests.rs write_exe pipes the body into `sh -c 'cat > "$1" && chmod 755 "$1"'`, so the write fd never exists in the test process.
