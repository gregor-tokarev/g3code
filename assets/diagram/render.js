// The raw diagram is never interpreted as markup or script.
(async () => {
  const root = document.getElementById("chart");
  const report = data => parent.postMessage({type:"diagram", ...data}, "*");
  try {
    const source = new TextDecoder().decode(
      Uint8Array.from(atob(root.dataset.source), ch => ch.charCodeAt(0))
    );
    await document.fonts.ready;
    await document.fonts.load("16px Inter");
    pele.mount(root, source, {
      links: false,
      images: false,
      zoom: false,
      autoDirection: false,
      sanitize: svg => DOMPurify.sanitize(svg, {
        FORBID_ATTR: ["href", "xlink:href", "src", "srcset"],
        FORBID_TAGS: ["a", "image", "foreignObject", "style"],
        USE_PROFILES: {svg: true, svgFilters: true},
        RETURN_DOM_FRAGMENT: true,
      }),
      onRender() {
        requestAnimationFrame(() => {
          const svg = root.querySelector("svg");
          if (!svg) {
            report({error:"The diagram could not be rendered."});
            return;
          }
          const box = svg.getBoundingClientRect();
          if (box.height > 2400) {
            svg.style.width = (box.width * 2400 / box.height) + "px";
            svg.style.height = "2400px";
          }
          const size = svg.getBoundingClientRect();
          report({width: Math.ceil(size.width),height: Math.ceil(size.height)});
        });
      },
      onError(error) {
        report({error: String(error.message || error)});
      },
    });
  } catch (error) {
    report({error: String(error.message || error)});
  }
})();
