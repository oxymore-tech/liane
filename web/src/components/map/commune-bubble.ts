import type { Map as MapLibreMap } from "maplibre-gl";
import { mapColors } from "./map-style";

export type BubbleTone = "Stop" | "Other" | "Minor";

const PREFIX = "commune-bubble";
const PIXEL_RATIO = 3;
const STROKE = 2;
const COUNT_FONT_SIZE = 20;
const MINOR_OPACITY = 0.6;

export const BUBBLE_BASE_RADIUS = 18;

export const bubbleImage = (tone: BubbleTone, count: number) =>
  `${PREFIX}/${tone}/${count > 1 && tone !== "Minor" ? count : ""}`;

function draw(tone: BubbleTone, count: string) {
  const colors = mapColors();
  const size = (BUBBLE_BASE_RADIUS + STROKE) * 2 * PIXEL_RATIO;
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const context = canvas.getContext("2d");
  if (!context) {
    return null;
  }
  context.scale(PIXEL_RATIO, PIXEL_RATIO);
  const center = BUBBLE_BASE_RADIUS + STROKE;
  context.beginPath();
  context.arc(center, center, BUBBLE_BASE_RADIUS, 0, 2 * Math.PI);
  context.globalAlpha = tone === "Minor" ? MINOR_OPACITY : 1;
  context.fillStyle = tone === "Stop" ? colors.liane : colors.gris;
  context.fill();
  if (tone !== "Minor") {
    context.lineWidth = STROKE;
    context.strokeStyle = colors.white;
    context.stroke();
  }
  context.fillStyle = colors.white;
  context.font = `700 ${COUNT_FONT_SIZE}px ${getComputedStyle(document.body).fontFamily}`;
  context.textAlign = "center";
  context.textBaseline = "middle";
  context.fillText(count, center, center + 1);
  return context.getImageData(0, 0, size, size);
}

/**
 * Les bulles sont des images, pas des cercles : seules les images comptent dans les collisions de
 * MapLibre, ce qui laisse la commune la plus importante l'emporter quand deux bulles se touchent.
 */
export function provideBubbleImages(map: MapLibreMap) {
  map.on("styleimagemissing", ({ id }) => {
    const [prefix, tone, count] = id.split("/");
    if (prefix !== PREFIX) {
      return;
    }
    const image = draw(tone as BubbleTone, count);
    if (image) {
      map.addImage(id, image, { pixelRatio: PIXEL_RATIO });
    }
  });
}
