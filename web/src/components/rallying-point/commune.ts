/**
 * Classes d'importance d'une commune, de la ville au village, selon sa population. Les seuils sont
 * ceux d'un territoire rural : à ajuster ici seulement.
 */
export const COMMUNE_RANKS = [
  { minPopulation: 5_000, radius: 18, nameMinZoom: 0 },
  { minPopulation: 1_500, radius: 13, nameMinZoom: 0 },
  { minPopulation: 500, radius: 9, nameMinZoom: 8 },
  { minPopulation: 0, radius: 4, nameMinZoom: 10 },
];

export const communeRank = (population: number | null) =>
  COMMUNE_RANKS.findIndex((rank) => (population ?? 0) >= rank.minPopulation);
