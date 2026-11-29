import Link from "next/link";
import type { MyLiane, MyTrips } from "@/api/types";
import { daysLabel, memberSection } from "@/components/liane/labels";
import { PointRoute } from "@/components/rallying-point/point-name";
import { linkClass, mutedClass, sectionTitleClass } from "@/components/ui";
import { TripCard } from "./trip-card";

const unsuitedLabel = (count: number, hasSuited: boolean) => {
  const others = hasSuited ? "autre trajet" : "trajet";
  return count === 1
    ? `1 ${others} ne correspond pas à vos jours ou à votre tronçon.`
    : `${count} ${others}s ne correspondent pas à vos jours ou à votre tronçon.`;
};

function Criteria({ liane }: { liane: MyLiane }) {
  return (
    <li className="py-2">
      <p>
        <span className="font-semibold">{liane.name}</span> : vos jours{" "}
        {daysLabel(liane.membership.week_days).toLowerCase()} ·{" "}
        <PointRoute {...memberSection(liane, liane.membership)} />
      </p>
      <p className="flex flex-wrap gap-x-4">
        <Link href={`/l/${liane.slug}?modifier=1`} className={linkClass}>
          Modifier
        </Link>
        <Link href={`/l/${liane.slug}`} className={linkClass}>
          Voir tous les trajets de la liane
        </Link>
      </p>
    </li>
  );
}

export function ProposedTrips({
  trips,
  lianes,
}: {
  trips: MyTrips;
  lianes: MyLiane[];
}) {
  if (lianes.length === 0) {
    return null;
  }
  const hasSuited = trips.proposed.length > 0;
  return (
    <section className="flex flex-col gap-3">
      <h2 className={sectionTitleClass}>Proposés dans mes lianes</h2>
      <div className="px-1">
        <p className={mutedClass}>
          Seulement les trajets de vos jours, sur votre tronçon, avec une place
          libre :
        </p>
        <ul className="divide-y divide-bordure">
          {lianes.map((liane) => (
            <Criteria key={liane.id} liane={liane} />
          ))}
        </ul>
      </div>
      {trips.proposed.map((trip) => (
        <TripCard key={trip.id} trip={trip} showLiane />
      ))}
      {!hasSuited && trips.unsuited_proposed_count === 0 && (
        <p className="px-1 text-gris">
          Aucun trajet proposé pour l'instant dans vos lianes.
        </p>
      )}
      {trips.unsuited_proposed_count > 0 && (
        <p className="px-1">
          {!hasSuited &&
            "Aucun trajet ne correspond à vos jours et à votre tronçon. "}
          {unsuitedLabel(trips.unsuited_proposed_count, hasSuited)}{" "}
          <Link href="/liane" className={linkClass}>
            Voir mes lianes
          </Link>
        </p>
      )}
    </section>
  );
}
