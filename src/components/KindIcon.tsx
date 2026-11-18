import { AudioLines, Box, Grid3x3, Image as ImageIcon, Music, PersonStanding, Type, Volume2 } from "lucide-react";

/** Icon for an asset kind (or media when the kind is unknown). */
export function KindIcon({ kind, media, size = 14, className }: { kind?: string; media?: string; size?: number; className?: string }) {
  const k = kind ?? media ?? "";
  const props = { size, strokeWidth: 1.9, className };
  switch (k) {
    case "model":
      return <Box {...props} />;
    case "animation":
      return <PersonStanding {...props} />;
    case "sheet":
      return <Grid3x3 {...props} />;
    case "image":
    case "icon":
    case "tile":
      return <ImageIcon {...props} />;
    case "music":
      return <Music {...props} />;
    case "sfx":
      return <Volume2 {...props} />;
    case "audio":
      return <AudioLines {...props} />;
    case "font":
      return <Type {...props} />;
    default:
      return media === "model" ? <Box {...props} /> : media === "audio" ? <AudioLines {...props} /> : <ImageIcon {...props} />;
  }
}
