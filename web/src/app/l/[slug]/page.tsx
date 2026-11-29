"use client";

import { useQuery, useQueryClient } from "@tanstack/react-query";
import dynamic from "next/dynamic";
import Link from "next/link";
import { useParams, useRouter, useSearchParams } from "next/navigation";
import { Suspense, useEffect, useState } from "react";
import { getLiane, leaveLiane, listMyLianes } from "@/api/lianes";
import { useAppContext } from "@/components/context-provider";
import { ConfirmDialog } from "@/components/dialog";
import { JoinForm } from "@/components/liane/join-form";
import {
  daysLabel,
  memberSection,
  routeLabel,
} from "@/components/liane/labels";
import {
  MemberCount,
  ScheduleTable,
  StopList,
} from "@/components/liane/liane-summary";
import { MemberList } from "@/components/liane/member-list";
import { UnreadBadge } from "@/components/liane/unread-badge";
import { PointRoute } from "@/components/rallying-point/point-name";
import { LianeTrips } from "@/components/trip/liane-trips";
import { TripSummaries } from "@/components/trip/trip-summaries";
import { Button, buttonClass, Card, Notice, Page } from "@/components/ui";

const RoutePreview = dynamic(() => import("@/components/map/route-preview"), {
  ssr: false,
});

const UUID_PATTERN = /^[0-9a-f-]{36}$/i;

function LianePage() {
  const { slug } = useParams<{ slug: string }>();
  const router = useRouter();
  const searchParams = useSearchParams();
  const wantsToJoin = searchParams.get("rejoindre") === "1";
  const wantsToEdit = searchParams.get("modifier") === "1";
  const wantedTrip = searchParams.get("trajet");
  const wantedTripPath = UUID_PATTERN.test(wantedTrip ?? "")
    ? `/trajet/${wantedTrip}`
    : null;
  const queryClient = useQueryClient();
  const { user, loading: userLoading } = useAppContext();
  const [formOpen, setFormOpen] = useState(false);
  const [leaving, setLeaving] = useState(false);

  const {
    data: liane,
    isError,
    refetch,
  } = useQuery({
    queryKey: ["liane", slug, user?.id ?? null],
    queryFn: () => getLiane(slug),
    enabled: !userLoading,
  });

  const { data: myLianes } = useQuery({
    queryKey: ["my-lianes", user?.id],
    queryFn: listMyLianes,
    enabled: Boolean(user),
  });
  const unreadCount =
    myLianes?.find((mine) => mine.slug === slug)?.unread_count ?? 0;

  const joinPath = wantedTripPath
    ? `/l/${slug}?rejoindre=1&trajet=${wantedTrip}`
    : `/l/${slug}?rejoindre=1`;
  const loginUrl = `/connexion?retour=${encodeURIComponent(joinPath)}`;
  const isMember = Boolean(liane?.membership);

  useEffect(() => {
    if (wantsToJoin && liane?.membership && wantedTripPath) {
      router.replace(wantedTripPath);
      return;
    }
    if (!wantsToJoin || !liane || liane.membership || !liane.is_active) return;
    if (user) {
      setFormOpen(true);
    } else {
      router.replace(loginUrl);
    }
  }, [wantsToJoin, wantedTripPath, user, liane, router, loginUrl]);

  const isMemberEditing = wantsToEdit && Boolean(liane?.membership);
  useEffect(() => {
    if (isMemberEditing) {
      setFormOpen(true);
    }
  }, [isMemberEditing]);

  const refresh = async () => {
    setFormOpen(false);
    router.replace(wantedTripPath ?? `/l/${slug}`);
    await queryClient.invalidateQueries({ queryKey: ["lianes"] });
    await refetch();
  };

  const leave = async () => {
    if (!liane) return;
    await leaveLiane(liane.id);
    setLeaving(false);
    await refresh();
  };

  if (isError) {
    return (
      <Page title="Liane introuvable">
        <Card>Cette liane n'existe pas ou n'est plus proposée.</Card>
      </Page>
    );
  }
  if (!liane) {
    return (
      <Page title="Liane">
        <p className="text-gris">Chargement…</p>
      </Page>
    );
  }

  return (
    <Page title={liane.name}>
      <div className="h-48 overflow-hidden rounded-card border border-bordure lg:h-72">
        <RoutePreview stops={liane.stops} route={liane.route?.coordinates} />
      </div>

      <Card>
        <h2 className="text-2xl font-extrabold">{liane.name}</h2>
        <p className="text-gris">{routeLabel(liane)}</p>
        <MemberCount liane={liane} />
        {!liane.is_active && (
          <Notice tone="warning" className="mt-2">
            Cette liane est désactivée : elle n'apparaît plus sur la carte.
          </Notice>
        )}

        {liane.membership && !formOpen && (
          <div className="mt-3 rounded-field bg-pale p-3 text-liane">
            <p className="font-semibold">Vous êtes membre de cette liane</p>
            <p className="text-sm">
              <PointRoute {...memberSection(liane, liane.membership)} /> ·{" "}
              {daysLabel(liane.membership.week_days)}
              {liane.membership.can_drive && " · vous pouvez conduire"}
            </p>
            <div className="mt-3 flex flex-wrap gap-2">
              <Button variant="secondary" onClick={() => setFormOpen(true)}>
                Modifier
              </Button>
              <Button variant="danger" onClick={() => setLeaving(true)}>
                Quitter la liane
              </Button>
              <ConfirmDialog
                open={leaving}
                onClose={() => setLeaving(false)}
                onConfirm={leave}
                title={`Quitter la liane « ${liane.name} » ?`}
                confirmLabel="Quitter la liane"
                cancelLabel="Rester membre"
                destructive
              >
                <p>
                  Vous ne verrez plus ses trajets ni ses messages. Vous pourrez
                  la rejoindre à nouveau.
                </p>
              </ConfirmDialog>
            </div>
          </div>
        )}

        {!isMember && !formOpen && liane.is_active && (
          <Button
            className="mt-3 w-full"
            onClick={() => (user ? setFormOpen(true) : router.push(loginUrl))}
          >
            Rejoindre
          </Button>
        )}
        {!isMember && !formOpen && !user && liane.is_active && (
          <p className="mt-2 text-center text-sm text-gris">
            Il faut un compte pour rejoindre. C'est gratuit.
          </p>
        )}
      </Card>

      {formOpen && (
        <Card>
          <h2 className="mb-3 text-lg font-bold">
            {isMember ? "Modifier mon trajet" : "Rejoindre la liane"}
          </h2>
          <JoinForm
            liane={liane}
            membership={liane.membership}
            onDone={refresh}
            onCancel={() => setFormOpen(false)}
          />
        </Card>
      )}

      {liane.membership && !formOpen && (
        <>
          <Link
            href={`/l/${slug}/messages`}
            className={`${buttonClass("secondary")} justify-between`}
          >
            <span>Messages de la liane</span>
            <UnreadBadge count={unreadCount} />
          </Link>
          <LianeTrips liane={liane} membership={liane.membership} />
        </>
      )}

      {!isMember && !formOpen && liane.is_active && (
        <TripSummaries liane={liane} isLoggedIn={Boolean(user)} />
      )}

      <Card>
        <h2 className="mb-1 font-bold">Arrêts</h2>
        <StopList
          liane={liane}
          highlighted={
            liane.membership
              ? [
                  liane.membership.board_stop_id,
                  liane.membership.alight_stop_id,
                ]
              : []
          }
        />
      </Card>

      <Card>
        <h2 className="mb-1 font-bold">Qui roule quand</h2>
        <ScheduleTable liane={liane} schedule={liane.schedule} />
      </Card>

      {liane.members && (
        <Card>
          <h2 className="mb-1 font-bold">Membres</h2>
          <MemberList
            liane={liane}
            members={liane.members}
            currentUserId={user?.id}
            canReport={isMember}
          />
        </Card>
      )}
    </Page>
  );
}

export default function Route() {
  return (
    <Suspense>
      <LianePage />
    </Suspense>
  );
}
