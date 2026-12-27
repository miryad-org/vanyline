export * as lymaille from './lymaille';
export * from './rpc';
export * from './connection';
export * from './workflow-domain';
// Types générés (ts-rs) des tableaux de bord et du widget scripté — régénérés par
// `cargo test -p vanyline-app --features ts-rs` / `-p vanyline-lib --features ts-rs`.
export * from './generated/dashboards/DashboardBody';
export * from './generated/dashboards/DashboardDef';
export * from './generated/dashboards/DashboardView';
export * from './generated/dashboards/Kind';
export * from './generated/dashboards/Layout';
export * from './generated/dashboards/Origin';
export * from './generated/dashboards/Resolved';
export * from './generated/dashboards/RunError';
export * from './generated/dashboards/RunRequest';
export * from './generated/dashboards/RunResponse';
export * from './generated/dashboards/Widget';
export * from './generated/dashboards/WidgetOutput';
export * from './generated/dashboards/WidgetRun';
