use igaming_market_sdk::{Client, Error, WageringRequest, WageringType};
fn main() -> Result<(), Error> {
    let api = Client::new()?;
    let geo = api.get_geo_profile("BR")?;
    println!("{} ({})", geo.country_name, geo.currency.code);
    println!("Providers {}", api.list_providers()?.total_providers);
    println!("Catalog entries {}", api.get_catalog()?.total_entries);
    println!("Games {}", api.search_games(Some("fruit"))?.total_results);
    let mut request = WageringRequest::new(100., 50., 35., 96.2);
    request.wagering_type = WageringType::DepositPlusBonus;
    let result = api.calculate_wagering(&request)?;
    println!("Turnover {}", result.total_turnover_required);
    println!("{}", api.get_compliance_report("BR")?.notice);
    Ok(())
}
