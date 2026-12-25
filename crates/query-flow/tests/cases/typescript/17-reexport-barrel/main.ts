import { source, sink } from "./lab.ts";
import { toSlug, initials } from "./lib/index.ts";

const title = `Quarterly report ${source()}`;

const post = {
  title,
  slug: toSlug(title),
  badge: initials(title),
};

sink("slug", post.slug);
sink("badge", post.badge);
sink("title", post.title);
sink("other-slug", toSlug("Release Notes"));
