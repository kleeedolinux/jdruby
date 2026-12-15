require "tzinfo"
tz = TZInfo::Timezone.get("America/New_York")
t = Time.utc(2024, 7, 1, 12)
p tz.utc_to_local(t).to_s
p tz.period_for_utc(t).abbreviation
p tz.utc_to_local(Time.utc(2024, 1, 1, 12)).to_s
p TZInfo::Timezone.get("Europe/Lisbon").now.class
p TZInfo::Timezone.all_identifiers.size > 300
