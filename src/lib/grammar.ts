// Search grammar help (contract §7, frozen from Iconarium's query.rs as ported in S5).
export const GRAMMAR: { example: string; meaning: string }[] = [
  { example: "crate wooden", meaning: "all words, case-insensitive, in name, path, tags and more" },
  { example: '"stone wall"', meaning: "exact phrase" },
  { example: "door -broken", meaning: "exclude a word (also -\"a phrase\")" },
  { example: "door_*", meaning: "glob on the asset name (* and ?)" },
  { example: "*/models/**/*door*", meaning: "glob on a file path (when it contains /)" },
  { example: "re:^(chest|barrel)_", meaning: "regular expression over the rest of the query" },
];
