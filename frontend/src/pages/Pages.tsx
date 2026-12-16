import { Block, Code, CountBadge, EmptyState, List, ListItem, ObjectHeader, PageContent, Trans } from "@kiesel-ui/kiesel";
import { useLocation, useNavigate, useParams } from "@solidjs/router";
import { FileQuestion as FileQuestionIcon, House as HouseIcon } from "lucide";
import { For, Show, createEffect, createMemo } from "solid-js";
import { CopView } from "../components/CopView";
import { DateSpanView } from "../components/DateSpanView";
import { SpecialView } from "../components/SpecialView";
import { TimeProgramView } from "../components/TimeProgramView";
import { paramOfAnchor, pointAt, takeJump } from "../components/JumpPalette";
import { ParamTable } from "../components/ParamTable";
import { useCatalog } from "../contexts/catalog";
import { useSocket } from "../contexts/socket";
import { t } from "../i18n";
import { normalizePath, pageIcon, pageName, parentPath, sectionRoot } from "../names";

/** A page of the catalog – the overview at /pages, the others below it: its sub pages, then its params */
export function Pages() {
  const { catalog } = useCatalog();
  const navigate = useNavigate();
  const params = useParams();
  const path = createMemo(() => normalizePath(params.pagePath));
  const page = createMemo(() => catalog().pages.find((p) => p.path === path()));
  const subPages = createMemo(() => catalog().pages.filter((p) => p.path !== "" && p.path !== path() && parentPath(p.path) === path()));
  const { socket, connected } = useSocket();
  // the gateway reads the page's params whose value isn't recent – on opening the page and after a reconnect
  createEffect(
    () => (connected() ? page()?.params : undefined),
    (pageParams) => {
      if (pageParams?.length) socket.emit("read", { params: pageParams });
    },
  );
  // a jump to a param (#param-hg1.outside_temp, from the jump palette): its row, once the page is drawn – once per jump
  const location = useLocation();
  createEffect(
    () => (page() ? { anchor: decodeURIComponent(location.hash.slice(1)), state: location.state } : undefined),
    (target) => {
      const key = target && paramOfAnchor(target.anchor);
      if (!key || !takeJump((target.state as { jump?: unknown } | undefined)?.jump)) return;
      requestAnimationFrame(() => pointAt(key));
    },
  );

  return (
    <>
      <ObjectHeader
        icon={path() === "" ? HouseIcon : pageIcon(path())}
        type={path() === "" ? undefined : t("pages.type")}
        title={path() === "" ? t("pages.overview") : pageName(path())}
      />
      <PageContent>
        <Show
          when={page()}
          fallback={
            <EmptyState
              icon={FileQuestionIcon}
              title={t("pages.notFound.title")}
              description={<Trans id="pages.notFound.description" markup={{ path: () => <Code>{path()}</Code> }} />}
            />
          }
        >
          {(current) => (
            <>
              <Show when={sectionRoot(path()) !== path() && subPages().length > 0}>
                <Block title={t("pages.subPages")} level={2}>
                  <List label={t("pages.subPages")} variant="inset">
                    <For each={subPages()} keyed={(sub) => sub.path}>
                      {(sub) => (
                        <ListItem
                          title={pageName(sub().path)}
                          icon={pageIcon(sub().path)}
                          trailing={<Show when={sub().params?.length}>{(n) => <CountBadge count={n()} />}</Show>}
                          href={`/pages/${sub().path}`}
                          onClick={() => navigate(`/pages/${sub().path}`)}
                        />
                      )}
                    </For>
                  </List>
                </Block>
              </Show>
              <Show when={current().view === "cop"}>
                <CopView device={current().params?.[0]?.device ?? "hg1"} />
              </Show>
              <Show when={current().view === "timeProgram"}>
                <TimeProgramView page={current()} />
              </Show>
              <Show when={current().view === "special"}>
                <SpecialView page={current()} />
              </Show>
              <Show when={current().view === "dateSpan"}>
                <DateSpanView page={current()} />
              </Show>
              <Show when={!current().view && current().params?.length}>
                <Block title={t("pages.params")} level={2}>
                  <ParamTable entries={current().params ?? []} label={t("pages.params")} />
                </Block>
              </Show>
            </>
          )}
        </Show>
      </PageContent>
    </>
  );
}
