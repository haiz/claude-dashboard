import Foundation

/// Critical glue: one reset plan and one assessment per account state from the current X and
/// settings. Rules live in `ResetPlanner` and `CriticalPlanner`; this file only feeds them.
extension DashboardViewModel {

    /// A stale fetch or an account that is not active gets its weekly reset and no advice.
    func resetPlan(for state: AccountUsageState, now: Date = Date()) -> ResetPlan {
        guard state.error == nil, state.account.status == .active else {
            return .week(state.usage?.sevenDay.resetsAt)
        }
        return ResetPlanner.plan(state.usage, params: criticalParameters, now: now)
    }

    /// `.none` for a stale fetch or an account that is not active.
    func criticalAssessment(for state: AccountUsageState, now: Date = Date()) -> CriticalAssessment {
        guard state.error == nil, state.account.status == .active else { return .none }
        return CriticalPlanner.assess(state.usage, deadline: resetPlan(for: state, now: now).deadline,
                                      params: criticalParameters, now: now)
    }

    func criticalBadge(for state: AccountUsageState) -> CriticalBadge? {
        CriticalPlanner.badge(for: criticalAssessment(for: state), params: criticalParameters,
                              plan: resetPlan(for: state))
    }

    /// Announces every account whose free reset should be pressed now, and takes back what no longer
    /// holds. Called after each refresh and by the reset monitor, since the last call comes with time
    /// alone. A stale or inactive account is left as it is.
    func remindFreeResets(now: Date = Date()) {
        var due: [ResetReminder.Item] = []
        var notDue: [UUID] = []
        for state in accountStates where state.usage != nil && state.error == nil && state.account.status == .active {
            if case .useNow(let before)? = resetPlan(for: state, now: now).advice {
                due.append(.init(accountId: state.id, name: state.account.shownEmail ?? state.account.shownName, before: before))
            } else {
                notDue.append(state.id)
            }
        }
        resetReminder.update(due: due, notDue: notDue)
    }

    private var criticalParameters: CriticalParameters {
        criticalSettings.parameters(x: ratioController.current.x)
    }
}
