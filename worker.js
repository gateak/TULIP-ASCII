// Nigina's tulips are a static site (./web). This Worker has one job: a visitor who arrives over
// plain http is sent to https, so the page never shows as "not secure". Everything else is the files.
export default {
  fetch(request, env) {
    const url = new URL(request.url);
    if (url.protocol === "http:" && url.hostname !== "localhost" && url.hostname !== "127.0.0.1") {
      url.protocol = "https:";
      return Response.redirect(url.href, 301);
    }
    return env.ASSETS.fetch(request);
  },
};
