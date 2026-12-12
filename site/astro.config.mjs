// @ts-check
import starlight from "@astrojs/starlight";
import { defineConfig } from "astro/config";
import starlightLlmsTxt from "starlight-llms-txt";
import { API_REFERENCE } from "./src/api-reference.mjs";
import { currentInstallLines, expressiveInstallLines } from "./src/install.mjs";
import { OG_IMAGES, ogTags } from "./src/og.mjs";
import { REPO_DOCS } from "./src/repo-docs.mjs";

// The SDK's npm line and the cargo lines in the docs follow
// release-notes/index.json (NOC-361, NOC-917).
const { npm, cargo } = currentInstallLines(new URL("../", import.meta.url));

// The rendered docs after the details: the guides and browser pages, then
// the use cases, the FAQ and the glossary.
const rest = REPO_DOCS.filter(
  (doc) => doc.file !== "spaces-and-invitations.md",
);
const split = rest.findIndex((doc) => doc.file === "use-cases.md");
const guides = rest.slice(0, split);
const reference = rest.slice(split);

/** The sidebar entry of the doc rendered from docs/`file`. */
const repoDoc = (file) => {
  const doc = REPO_DOCS.find((d) => d.file === file);
  if (!doc) throw new Error(`no rendered doc ${file}`);
  return { label: doc.label, slug: doc.slug };
};

export default defineConfig({
  site: "https://nocentraldb.io",
  output: "static",
  // The erasure page moved from /shredding/ (owner, 2026-11-20, Q5); old links still arrive.
  // The RFC page is gone (the owner, 2026-12-12, NOC-917); its address leads
  // to the RFC index in the repository.
  redirects: {
    "/docs/concepts/shredding/": "/docs/concepts/erasure/",
    "/docs/rfcs/":
      "https://github.com/nocentraldb/nocentraldb/blob/main/docs/rfc/README.md",
  },
  // Inline every stylesheet, so a built page also renders where only the
  // HTML file is served, such as a phone preview of the draft.
  build: { inlineStylesheets: "always" },
  integrations: [
    starlight({
      title: "NoCentralDB",
      logo: {
        src: "./src/assets/brand/ncdb-wordmark-dark.svg",
        replacesTitle: true,
      },
      favicon: "/brand/ncdb-favicon-dark.ico",
      components: {
        ThemeProvider: "./src/components/starlight/ThemeProvider.astro",
        ThemeSelect: "./src/components/starlight/ThemeSelect.astro",
        SiteTitle: "./src/components/starlight/SiteTitle.astro",
      },
      description:
        "A local-first database for apps where people and agents work on the same data.",
      social: [
        {
          icon: "github",
          label: "GitHub",
          href: "https://github.com/nocentraldb/nocentraldb",
        },
      ],
      customCss: ["./src/styles/tokens.css", "./src/styles/starlight.css"],
      head: [
        {
          tag: "link",
          attrs: { rel: "preconnect", href: "https://fonts.googleapis.com" },
        },
        {
          tag: "link",
          attrs: {
            rel: "preconnect",
            href: "https://fonts.gstatic.com",
            crossorigin: true,
          },
        },
        // Every docs page shares one Open Graph image (NOC-410); the
        // twitter:card entry replaces Starlight's own, with the same value.
        ...ogTags(OG_IMAGES.docs).map(([key, name, content]) => ({
          tag: "meta",
          attrs: { [key]: name, content },
        })),
      ],
      // The details after Getting started, in the owner's order of
      // 2026-12-12 (NOC-917): a larger schema in the overview; inviting
      // devices, agents and people; setting up a relay; how a change flows.
      // Then the guides and the rest of the docs rendered from docs/
      // (NOC-361), and what is not built yet.
      sidebar: [
        { label: "Getting started", slug: "docs" },
        { label: "Overview", slug: "docs/how-it-works" },
        { label: "Spaces and members", slug: "docs/concepts/spaces" },
        repoDoc("spaces-and-invitations.md"),
        { label: "The relay", slug: "docs/concepts/relay" },
        { label: "Set up a relay", slug: "docs/relay-setup" },
        { label: "Copies and convergence", slug: "docs/concepts/convergence" },
        { label: "Erasing a person", slug: "docs/concepts/erasure" },
        ...guides.map(({ label, slug }) => ({ label, slug })),
        { label: "Not built yet", slug: "docs/not-built-yet" },
        ...reference.map(({ label, slug }) => ({ label, slug })),
        { label: "API", slug: "docs/api" },
        { label: API_REFERENCE.label, slug: API_REFERENCE.slug },
      ],
      // A shell command sits in a plain frame: the terminal frame's empty
      // title bar took a third of a one-line command's height (D1, NOC-360).
      expressiveCode: {
        defaultProps: { frame: "code" },
        plugins: [expressiveInstallLines({ npm, cargo })],
      },
      plugins: [starlightLlmsTxt()],
    }),
  ],
});
