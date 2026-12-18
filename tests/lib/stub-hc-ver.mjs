// stub-hc plus `--version` (the shared stub-hc.mjs answers nothing to it).
if (process.argv[2] === "--version") console.log("hc 0.1.23");
else await import("./stub-hc.mjs");
