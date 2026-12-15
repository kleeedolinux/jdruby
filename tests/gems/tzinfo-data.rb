# tzinfo-data: Ruby data source (no system zoneinfo), conversions across DST
require "tzinfo"
TZInfo::DataSource.set(:ruby)
z = TZInfo::Timezone.get("Europe/Berlin")
p TZInfo::DataSource.get.class
p z.utc_to_local(Time.utc(2024, 1, 1, 12)).to_s, z.utc_to_local(Time.utc(2024, 7, 1, 12)).to_s
p z.period_for_utc(Time.utc(2024, 7, 1)).abbreviation, z.canonical_identifier
p TZInfo::Timezone.all_identifiers.size > 300
