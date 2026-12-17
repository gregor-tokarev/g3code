# Offline Mermaid renderer

The desktop embeds the browser bundles from Pele 1.8.0 (MIT) and DOMPurify 3.4.17 (Apache 2.0 or MPL 2.0). The original licenses are beside these files. Both packages match the integrity hashes in the upstream T3 Code lockfile at revision `4dc9050a32cbc5c67b8919e01593ed6aeee0be7b`.

- [Pele](https://registry.npmjs.org/pele/-/pele-1.8.0.tgz) provides `package/dist/pele.global.js`.
- [DOMPurify](https://registry.npmjs.org/dompurify/-/dompurify-3.4.17.tgz) provides `package/dist/purify.min.js`.

`render.js` mounts a single diagram in an isolated offline page. The Rust client passes the file text as base64. The page reports dimensions or a parser error to the outer frame. The viewer receives a PNG and closes the page.
