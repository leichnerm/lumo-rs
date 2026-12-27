export const pages = ["Live", "Devices", "Camera", "Room", "Music", "Inspector"] as const;
export type Page = (typeof pages)[number];

export const diagnostics = [
  { name: "Performance", hash: "#inspector" },
  { name: "Scene", hash: "#inspector/scene" },
  { name: "Frames", hash: "#inspector/frames" },
] as const;

export function inspectorSection(hash: string) {
  return diagnostics.find(section => section.hash === hash)?.name;
}

export function pageFromHash(hash: string): Page {
  if (inspectorSection(hash)) return "Inspector";
  return pages.find((page) => hash === `#${page.toLowerCase()}`) ?? "Live";
}
