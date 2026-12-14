import { useViewPrefs } from './useViewPrefs'

export interface TurnInPlannerPrefs {
  startZone: string
  includeProduction: boolean
  productionScope: 'recipes' | 'anything'
  scope: 'quests' | 'orders' | 'both'
  [key: string]: unknown
}

/**
 * Shared control state for every turn-in planner surface (Quests tab and
 * dashboard widget). One screenKey means one persisted object and one reactive
 * instance - the two surfaces always show the same From zone and mode.
 */
export function useTurnInPlannerPrefs() {
  return useViewPrefs<TurnInPlannerPrefs>('turn-in-planner', {
    startZone: '',
    includeProduction: false,
    productionScope: 'recipes',
    scope: 'both',
  })
}
