import type { components, paths } from "./schema";

type Schemas = components["schemas"];

export type Accepted = Schemas["Accepted"];
export type AccessMode = Schemas["AccessMode"];
export type AccessPolicy = Schemas["AccessPolicy"];
export type Context = Schemas["Context"];
export type CreatedInvitation = Schemas["CreatedInvitation"];
export type CreatedToken = Schemas["CreatedToken"];
export type InvitationInfo = Schemas["InvitationInfo"];
export type MemberInfo = Schemas["MemberInfo"];
export type Role = Schemas["Role"];
export type SpaceInfo = Schemas["SpaceInfo"];
export type SpaceSettings = Schemas["SpaceSettings"];
export type TokenInfo = Schemas["TokenInfo"];
export type UserInfo = Schemas["UserInfo"];

// Content (phase 3–5 routes).
export type AnalysisInput = Schemas["AnalysisInput"];
export type AnalysisRelevance = Schemas["AnalysisRelevance"];
export type AnalysisStatus = Schemas["AnalysisStatus"];
export type AnalysisSummary = Schemas["AnalysisSummary"];
export type AnalysisView = Schemas["AnalysisView"];
export type ArticleStatus = Schemas["ArticleStatus"];
export type Backlink = Schemas["Backlink"];
export type CitedSource = Schemas["CitedSource"];
export type CitedSourceInput = Schemas["CitedSourceInput"];
export type Confidence = Schemas["Confidence"];
export type FeedView = Schemas["FeedView"];
export type Impact = Schemas["Impact"];
export type LinkFrom = Schemas["LinkFrom"];
export type LinkedNews = Schemas["LinkedNews"];
export type NewsStatus = Schemas["NewsStatus"];
export type NewsSummary = Schemas["NewsSummary"];
export type NewsView = Schemas["NewsView"];
export type PageInput = Schemas["PageInput"];
export type PageKind = Schemas["PageKind"];
export type PageSummary = Schemas["PageSummary"];
export type PageView = Schemas["PageView"];
export type ReviewInput = Schemas["ReviewInput"];
export type ReviewState = Schemas["ReviewState"];
export type SearchHit = Schemas["SearchHit"];
export type SearchKind = Schemas["SearchKind"];
export type Skill = Schemas["Skill"];
export type SkillInput = Schemas["SkillInput"];
export type SkillSummary = Schemas["SkillSummary"];
export type StaleItem = Schemas["StaleItem"];
export type Tag = Schemas["Tag"];
export type TagInput = Schemas["TagInput"];
export type TagRef = Schemas["TagRef"];
export type Topic = Schemas["Topic"];
export type TopicDetail = Schemas["TopicDetail"];
export type TopicInput = Schemas["TopicInput"];
export type VersionSummary = Schemas["VersionSummary"];
export type VersionView = Schemas["VersionView"];
export type Warning = Schemas["Warning"];
export type WorkQueue = Schemas["WorkQueue"];

type QueryOf<P extends keyof paths> = NonNullable<NonNullable<paths[P]["get"]>["parameters"]["query"]>;

export type NewsQuery = QueryOf<"/api/news">;
export type AnalysesQuery = QueryOf<"/api/analyses">;
export type SearchQuery = QueryOf<"/api/search">;
