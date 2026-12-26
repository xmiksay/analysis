import { createRouter, type RouteRecordRaw, type RouterHistory } from "vue-router";
import type { Role } from "@/api/types";
import { useContextStore } from "@/stores/context";
import NotFoundView from "@/views/NotFoundView.vue";

declare module "vue-router" {
  interface RouteMeta {
    /** The lowest space role that may open the route. */
    minRole?: Role;
  }
}

/** Write routes are the editors'. */
const editRoutes = (routes: RouteRecordRaw[]): RouteRecordRaw[] =>
  routes.map((r) => ({ ...r, meta: { ...r.meta, minRole: "editor" } }) as RouteRecordRaw);

const notFound: RouteRecordRaw = { path: "/:pathMatch(.*)*", name: "not-found", component: NotFoundView };

const baseRoutes: RouteRecordRaw[] = [
  { path: "/", name: "home", component: () => import("@/views/base/HomeView.vue") },
  notFound,
];

const spaceRoutes: RouteRecordRaw[] = [
  { path: "/", name: "dashboard", component: () => import("@/views/DashboardView.vue") },
  // The installed app's start page (the manifest's `start_url`, src/space/routes/manifest.rs).
  { path: "/today", name: "today", component: () => import("@/views/TodayView.vue") },
  // Reading routes: exactly the record link paths of docs/api/domain.md → Links.
  { path: "/news", name: "news", component: () => import("@/views/news/NewsListView.vue") },
  { path: "/news/:id", name: "news-item", component: () => import("@/views/news/NewsView.vue"), props: true },
  { path: "/analyses", name: "analyses", component: () => import("@/views/analyses/AnalysesView.vue") },
  {
    path: "/analyses/:slug",
    name: "analysis",
    component: () => import("@/views/analyses/AnalysisView.vue"),
    props: true,
  },
  { path: "/topics/:slug", name: "topic", component: () => import("@/views/topics/TopicView.vue"), props: true },
  {
    path: "/topics/:slug/overview/:page",
    name: "overview-page",
    component: () => import("@/views/topics/PageView.vue"),
    props: true,
  },
  { path: "/topics/:slug/review", name: "review", component: () => import("@/views/topics/PageView.vue"), props: true },
  { path: "/feeds", name: "feeds", component: () => import("@/views/feeds/FeedsView.vue") },
  { path: "/sources", name: "sources", component: () => import("@/views/sources/SourcesView.vue") },
  { path: "/sources/:domain", name: "source", component: () => import("@/views/sources/SourceView.vue"), props: true },
  { path: "/attachments", name: "attachments", component: () => import("@/views/attachments/AttachmentsView.vue") },
  {
    path: "/attachments/:id",
    name: "attachment",
    component: () => import("@/views/attachments/AttachmentView.vue"),
    props: true,
  },
  { path: "/series", name: "series", component: () => import("@/views/series/SeriesListView.vue") },
  { path: "/markets", name: "markets", component: () => import("@/views/series/MarketsView.vue") },
  { path: "/series/:slug", name: "series-item", component: () => import("@/views/series/SeriesView.vue"), props: true },
  { path: "/digests", name: "digests", component: () => import("@/views/digests/DigestsView.vue") },
  { path: "/digests/:run", name: "digest", component: () => import("@/views/digests/DigestView.vue"), props: true },
  { path: "/search", name: "search", component: () => import("@/views/SearchView.vue") },
  { path: "/tags", name: "tags", component: () => import("@/views/tags/TagsView.vue") },
  { path: "/skills", name: "skills", component: () => import("@/views/skills/SkillsView.vue") },
  { path: "/skills/:slug", name: "skill", component: () => import("@/views/skills/SkillView.vue"), props: true },
  // Editing: create routes live under /new, so no slug (`new` is a valid one) can shadow them.
  ...editRoutes([
    { path: "/new/topic", name: "topic-new", component: () => import("@/views/topics/TopicForm.vue") },
    { path: "/topics/:slug/edit", name: "topic-edit", component: () => import("@/views/topics/TopicForm.vue"), props: true },
    { path: "/topics/:slug/new-page", name: "page-new", component: () => import("@/views/topics/PageForm.vue"), props: true },
    {
      path: "/topics/:slug/overview/:page/edit",
      name: "page-edit",
      component: () => import("@/views/topics/PageForm.vue"),
      props: true,
    },
    {
      path: "/topics/:slug/review/edit",
      name: "review-edit",
      component: () => import("@/views/topics/PageForm.vue"),
      props: (route) => ({ slug: route.params.slug, review: true }),
    },
    { path: "/new/analysis", name: "analysis-new", component: () => import("@/views/analyses/AnalysisForm.vue") },
    {
      path: "/analyses/:slug/edit",
      name: "analysis-edit",
      component: () => import("@/views/analyses/AnalysisForm.vue"),
      props: true,
    },
    { path: "/new/news", name: "news-new", component: () => import("@/views/news/NewsForm.vue") },
    { path: "/news/:id/edit", name: "news-edit", component: () => import("@/views/news/NewsForm.vue"), props: true },
    {
      path: "/sources/:domain/edit",
      name: "source-edit",
      component: () => import("@/views/sources/SourceForm.vue"),
      props: true,
    },
    { path: "/new/skill", name: "skill-new", component: () => import("@/views/skills/SkillForm.vue") },
    { path: "/skills/:slug/edit", name: "skill-edit", component: () => import("@/views/skills/SkillForm.vue"), props: true },
    { path: "/new/series", name: "series-new", component: () => import("@/views/series/SeriesForm.vue") },
    { path: "/series/:slug/edit", name: "series-edit", component: () => import("@/views/series/SeriesForm.vue"), props: true },
    // Not under /series: a series may be called `import`.
    { path: "/import/series", name: "series-import", component: () => import("@/views/series/SeriesImport.vue") },
    {
      path: "/attachments/:id/edit",
      name: "attachment-edit",
      component: () => import("@/views/attachments/AttachmentForm.vue"),
      props: true,
    },
  ]),
  // A followed space's shared results, read-only (docs/api/spaces.md → Reading a followed space).
  {
    path: "/@:space",
    component: () => import("@/views/shared/SharedSpaceView.vue"),
    props: true,
    children: [
      { path: "", name: "shared", component: () => import("@/views/shared/SharedHomeView.vue"), props: true },
      { path: "topics/:slug", name: "shared-topic", component: () => import("@/views/shared/SharedTopicView.vue"), props: true },
      {
        path: "topics/:slug/overview/:page",
        name: "shared-page",
        component: () => import("@/views/shared/SharedPageView.vue"),
        props: true,
      },
      { path: "analyses", name: "shared-analyses", component: () => import("@/views/shared/SharedAnalysesView.vue"), props: true },
      {
        path: "analyses/:slug",
        name: "shared-analysis",
        component: () => import("@/views/shared/SharedAnalysisView.vue"),
        props: true,
      },
      { path: "digests", name: "shared-digests", component: () => import("@/views/shared/SharedDigestsView.vue"), props: true },
      { path: "digests/:run", name: "shared-digest", component: () => import("@/views/shared/SharedDigestView.vue"), props: true },
      { path: "news", name: "shared-news", component: () => import("@/views/shared/SharedNewsView.vue"), props: true },
    ],
  },
  // Open to non-members too: accepting is how they become one.
  { path: "/invite/:token", name: "invite", component: () => import("@/views/space/InviteView.vue"), props: true },
  { path: "/members", name: "members", component: () => import("@/views/space/MembersView.vue") },
  // Any member manages the space's public links (docs/api/shares.md).
  { path: "/shares", name: "shares", component: () => import("@/views/shares/SharesView.vue") },
  {
    path: "/invitations",
    name: "invitations",
    component: () => import("@/views/space/InvitationsView.vue"),
    meta: { minRole: "admin" },
  },
  { path: "/tokens", name: "tokens", component: () => import("@/views/space/TokensView.vue"), meta: { minRole: "admin" } },
  { path: "/feed-tokens", name: "feed-tokens", component: () => import("@/views/space/FeedTokensView.vue") },
  {
    path: "/settings",
    name: "settings",
    component: () => import("@/views/space/SettingsView.vue"),
    meta: { minRole: "admin" },
  },
  notFound,
];

/** One bundle serves both host kinds, so the route set follows `/api/context`'s `kind`. */
export function createAppRouter(history: RouterHistory, kind: "base" | "space") {
  const router = createRouter({ history, routes: kind === "space" ? spaceRoutes : baseRoutes });

  router.beforeEach((to) => {
    // A cross-space link to the own space (`/@{own}/…`) is read through the own routes.
    const own = useContextStore().space?.slug;
    const space = to.params.space;
    if (own && typeof space === "string" && space.toLowerCase() === own && to.path.startsWith("/@")) {
      return { path: to.path.slice(space.length + 2) || "/", query: to.query, hash: to.hash, replace: true };
    }
    const min = to.meta.minRole;
    // A non-member gets the no-access page from the layout on every route but the invitation.
    if (!min || useContextStore().can(min)) return true;
    return { name: "not-found", params: { pathMatch: to.path.slice(1).split("/") }, replace: true };
  });

  return router;
}
