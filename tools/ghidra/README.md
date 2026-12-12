# Ghidra

`DumpAll.java` decompiles every function of the program to one C file:

```sh
analyzeHeadless /tmp/ghproj d2p -import d2p.exe \
  -scriptPath tools/ghidra -postScript DumpAll.java /tmp/d2p_decomp.c -overwrite
```

The addresses in `docs/RE_NOTES.md` refer to Ghidra's default names in that output
(`FUN_<address>`).
