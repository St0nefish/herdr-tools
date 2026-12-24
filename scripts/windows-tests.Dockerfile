# Wine without a display, for scripts/test-windows.sh. Built from stdin (no build context); the repo is mounted at run time.
FROM debian:trixie-slim
RUN apt-get update \
  && apt-get install -y --no-install-recommends wine wine64 \
  && rm -rf /var/lib/apt/lists/*
# mscoree, mshtml: no Mono or Gecko installer dialog when the prefix is made.
ENV WINEDEBUG=-all WINEDLLOVERRIDES="mscoree,mshtml="
