import dayjs from 'dayjs'
import { invoke } from '@tauri-apps/api/core'

export interface TimesheetConnection {
    api_url: string
    api_token: string
    work_start?: string
    week_hours?: number
    work_days?: string[]
    state?: string
}

interface CachedHistory {
    coveredUntil: string
    totalSeconds: number
}

export interface Timesheet {
    id: number
    begin: string
    end: string | null
    duration: number
}

async function apiGet(connection: TimesheetConnection, path: string): Promise<Response> {
    return fetch(`${connection.api_url.replace(/\/+$/, '')}/api/${path}`, {
        headers: { Authorization: `Bearer ${connection.api_token}`, Accept: 'application/json' },
        signal: AbortSignal.timeout(30_000),
    })
}

export interface EmploymentStatistics {
    userId: number
    start: string
    end: string | null
    today: string
    monthTargetSeconds: number
    targetThroughTodaySeconds: number
}

export async function getEmploymentStatistics(connection: TimesheetConnection): Promise<EmploymentStatistics | null> {
    return getProfileStatistics(connection)
}

export const holidayRegions = {
    NATIONAL: 'Germany (nationwide)',
    BW: 'Baden-Württemberg', BY: 'Bayern', BE: 'Berlin', BB: 'Brandenburg',
    HB: 'Bremen', HH: 'Hamburg', HE: 'Hessen', MV: 'Mecklenburg-Vorpommern',
    NI: 'Niedersachsen', NW: 'Nordrhein-Westfalen', RP: 'Rheinland-Pfalz', SL: 'Saarland',
    SN: 'Sachsen', ST: 'Sachsen-Anhalt', SH: 'Schleswig-Holstein', TH: 'Thüringen',
}

const holidayCache = new Map<string, { dates: Set<string>; expires: number }>()

async function getHolidayDates(region: string, year: number): Promise<Set<string>> {
    const key = `${region}-${year}`
    const cached = holidayCache.get(key)
    if (cached && cached.expires > Date.now()) return cached.dates

    const params = new URLSearchParams({ jahr: String(year), nur_land: region })
    const response = await fetch(`https://feiertage-api.de/api/?${params}`, {
        signal: AbortSignal.timeout(10_000),
    })
    if (!response.ok) throw new Error(`Failed to load public holidays for ${year} (HTTP ${response.status}).`)
    const data = await response.json()
    if (!data || typeof data !== 'object' || Array.isArray(data)) {
        throw new Error(`Invalid public holiday data for ${year}.`)
    }

    const dates = new Set<string>()
    const holidays = Object.values(data)
    if (holidays.length === 0) throw new Error(`No public holiday data for ${year}.`)
    for (const holiday of holidays) {
        const { datum, hinweis } = (holiday ?? {}) as { datum?: unknown; hinweis?: unknown }
        if (typeof datum !== 'string' || !datum.startsWith(`${year}-`)
            || dayjs(datum).format('YYYY-MM-DD') !== datum || typeof hinweis !== 'string') {
            throw new Error(`Invalid public holiday data for ${year}.`)
        }
        // Entries with a note only apply in parts of a state or under special conditions.
        if (hinweis.trim() === '') dates.add(datum)
    }
    holidayCache.set(key, { dates, expires: Date.now() + 24 * 60 * 60 * 1000 })
    return dates
}

export const scheduleDays = ['Su', 'Mo', 'Tu', 'We', 'Th', 'Fr', 'Sa']

function isDate(value: unknown): value is string {
    return typeof value === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(value)
        && dayjs(value).format('YYYY-MM-DD') === value
}

export async function getWorkSchedule(connection: TimesheetConnection) {
    const user = await getKimaiUser(connection)
    const preferences = new Map<string, unknown>((Array.isArray(user.preferences) ? user.preferences : [])
        .map((preference: { name: string; value: unknown }) => [preference.name, preference.value]))
    const start = preferences.get('work_start_day')
    const end = preferences.get('work_last_day')
    const mode = preferences.get('work_contract_type')
    const daily = ['sunday', 'monday', 'tuesday', 'wednesday', 'thursday', 'friday', 'saturday']
        .map((day) => Number(preferences.get(`work_${day}`) ?? 0))
    const hasDaily = (mode === 'day' || mode === undefined)
        && daily.every((seconds) => Number.isFinite(seconds) && seconds >= 0)
        && daily.some((seconds) => seconds > 0)

    const weekSeconds = Number(preferences.get('hours_per_week'))
    const hasWeekHours = mode === 'week' && Number.isFinite(weekSeconds) && weekSeconds > 0
    const days = new Set(String(preferences.get('work_days_week') ?? '').split(',').map(Number))
    const hasWeekDays = mode === 'week'
        && [...days].every((day) => Number.isInteger(day) && day >= 1 && day <= 7)

    const selectedDays = hasWeekDays
        ? scheduleDays.filter((_, index) => days.has(index || 7))
        : scheduleDays.filter((day) => connection.work_days?.includes(day))
    const seconds = hasWeekHours ? weekSeconds : (connection.week_hours ?? 0) * 3600
    const dailySeconds = hasDaily ? daily : scheduleDays.map((day) =>
        selectedDays.includes(day) ? seconds / selectedDays.length : 0)

    return {
        user,
        start: isDate(start) ? start : connection.work_start,
        end: isDate(end) ? end : null,
        dailySeconds,
        needsStart: !isDate(start),
        needsHours: !hasDaily && !hasWeekHours,
        needsDays: !hasDaily && !hasWeekDays,
    }
}

async function getProfileStatistics(connection: TimesheetConnection): Promise<EmploymentStatistics | null> {
    const { user, start: workStart, end, dailySeconds } = await getWorkSchedule(connection)
    if (!isDate(workStart) || (end && end < workStart)
        || dailySeconds.some((value) => !Number.isFinite(value) || value < 0 || value > 86400)
        || !dailySeconds.some((value) => value > 0)) return null
    const now = user.timezone
        ? dayjs(new Intl.DateTimeFormat('sv-SE', { timeZone: user.timezone, year: 'numeric', month: '2-digit', day: '2-digit' }).format(new Date()))
        : dayjs().startOf('day')
    const today = now.format('YYYY-MM-DD')
    const monthStart = now.startOf('month')
    const monthEnd = now.endOf('month')
    const configuredRegion = connection.state?.trim().toUpperCase() ?? ''
    const region = Object.prototype.hasOwnProperty.call(holidayRegions, configuredRegion) ? configuredRegion : 'NATIONAL'
    const lastDay = end && end < monthEnd.format('YYYY-MM-DD') ? dayjs(end) : monthEnd
    const holidaysByYear = new Map<number, Set<string>>()
    if (configuredRegion !== 'NONE' && !dayjs(workStart).isAfter(lastDay)) {
        for (let year = dayjs(workStart).year(); year <= lastDay.year(); year++) {
            holidaysByYear.set(year, await getHolidayDates(region, year))
        }
    }
    let monthTarget = 0
    let targetThroughToday = 0
    for (let day = dayjs(workStart); !day.isAfter(monthEnd); day = day.add(1, 'day')) {
        if (end && day.format('YYYY-MM-DD') > end) break
        if (holidaysByYear.get(day.year())?.has(day.format('YYYY-MM-DD'))) continue
        const seconds = dailySeconds[day.day()]
        if (!day.isBefore(monthStart)) monthTarget += seconds
        if (!day.isAfter(now)) targetThroughToday += seconds
    }
    return {
        userId: user.id, start: workStart, end, today,
        monthTargetSeconds: Math.round(monthTarget),
        targetThroughTodaySeconds: Math.round(targetThroughToday),
    }
}

async function getKimaiUser(connection: TimesheetConnection) {
    const response = await apiGet(connection, 'users/me')
    if (!response.ok) throw new Error(`Failed to identify Kimai user (HTTP ${response.status}).`)
    const user = await response.json()
    if (!Number.isInteger(user?.id)) throw new Error('Invalid Kimai user response.')
    return user
}

export async function getActivities(
    connection: TimesheetConnection,
    begin: string,
    end: string,
): Promise<Timesheet[]> {
    const list: Timesheet[] = []
    const pageSize = 500
    const params = new URLSearchParams({ begin, end, size: String(pageSize), order: 'ASC' })
    let totalPages = 0
    for (let page = 1; ; page++) {
        params.set('page', String(page))
        const response = await apiGet(connection, `timesheets?${params}`)
        // If pagination headers are unavailable, a full final page needs one more request.
        if (page > 1 && totalPages === 0 && response.status === 404) break
        if (!response.ok) throw new Error(`Failed to load timesheets (HTTP ${response.status}).`)
        const data = await response.json()
        if (!Array.isArray(data) || data.some((entry) =>
            !Number.isInteger(entry.id) || typeof entry.begin !== 'string' ||
            !Number.isFinite(entry.duration) || entry.duration < 0,
        )) {
            throw new Error('Invalid timesheets response.')
        }
        list.push(...data)
        totalPages = Number(response.headers.get('X-Total-Pages'))
        if (data.length === 0 || (totalPages > 0 ? page >= totalPages : data.length < pageSize)) break
    }
    return list
}

// Only finished months are cached. Existing history is refreshed exclusively on request.
export async function getHistoricalSeconds(
    connection: TimesheetConnection,
    now = dayjs(),
    rebuild = false,
    employment?: EmploymentStatistics,
): Promise<number> {
    const startDate = employment?.start ?? connection.work_start
    const start = dayjs(`${startDate}T00:00:00`)
    if (!start.isValid()) throw new Error('Please configure a valid calculation start date.')
    const monthStart = dayjs(employment?.today ?? now).startOf('month')
    const contractBoundary = employment?.end ? dayjs(employment.end).add(1, 'day') : monthStart
    const boundary = contractBoundary.isBefore(monthStart) ? contractBoundary : monthStart
    if (!start.isBefore(boundary)) return 0

    const userId = employment?.userId ?? (await getKimaiUser(connection)).id
    const scope = JSON.stringify([connection.api_url.replace(/\/+$/, ''), userId, startDate, employment?.end ?? null])
    const cached = rebuild ? null : await invoke<CachedHistory | null>('read_timesheet_cache', { scope })
    if (cached && (!Number.isSafeInteger(cached.totalSeconds) || cached.totalSeconds < 0)) {
        throw new Error('Invalid history cache. Please rebuild it in Settings.')
    }
    const coveredUntil = cached ? dayjs(cached.coveredUntil) : start
    if (!coveredUntil.isValid() || coveredUntil.isAfter(boundary) || coveredUntil.isBefore(start)) {
        throw new Error('Invalid history cache. Please rebuild it in Settings.')
    }
    if (coveredUntil.isSame(boundary)) return cached!.totalSeconds

    const activities = await getActivities(connection,
        coveredUntil.format('YYYY-MM-DDTHH:mm:ss'),
        boundary.subtract(1, 'second').format('YYYY-MM-DDTHH:mm:ss'),
    )
    if (activities.some((activity) => !activity.end)) {
        throw new Error('Please stop the running timesheet from a previous month before loading history.')
    }
    const totalSeconds = (cached?.totalSeconds ?? 0) +
        activities.reduce((total, activity) => total + activity.duration, 0)
    await invoke('write_timesheet_cache', {
        scope,
        history: { coveredUntil: boundary.format('YYYY-MM-DDTHH:mm:ss'), totalSeconds },
    })
    return totalSeconds
}
