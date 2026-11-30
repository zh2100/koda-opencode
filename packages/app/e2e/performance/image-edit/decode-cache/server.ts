const server = Bun.serve({
  hostname: "127.0.0.1",
  port: Number(process.env.DECODE_CACHE_PORT ?? 48183),
  fetch(request) {
    if (new URL(request.url).pathname !== "/") return new Response(null, { status: 404 })
    return new Response(Bun.file(new URL("./index.html", import.meta.url)), {
      headers: {
        "Content-Type": "text/html; charset=utf-8",
        "Cache-Control": "no-store",
        "Content-Security-Policy":
          "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src blob:; connect-src 'none'",
      },
    })
  },
})
console.log(`Standalone decoded-image reproduction: ${server.url}`)
