# Definitions

An operator has one definition, a TOML file named after it: `oracle.toml` gives the geofeed `oracle.csv`. The name is made of lowercase letters, digits and hyphens.

The definitions are in the [`operators`](../operators) directory of this repository and are built into the binary.

```toml
asn = [8069, 8075]
extract = '.values[] | select(.name | startswith("AzureCloud.")) | .properties | {region, prefix: .addressPrefixes[]}'
skip = ["northeurope2"]

[source]
url = "https://www.microsoft.com/en-us/download/details.aspx?id=56519"
link = 'https://download\.microsoft\.com/download/[^"]+/ServiceTags_Public_[0-9]+\.json'

[regions]
westeurope = { country = "NL" }
uksouth = { country = "GB", region = "GB-ENG", city = "London" }
```

## Fields

| Field | Required | Value |
|---|---|---|
| `asn` | yes | the ASes that announce the operator's prefixes |
| `extract` | yes | the jq filter that reads the range file |
| `source.url` | yes | the `https` URL of the range file, or of the page that links to it |
| `source.link` | no | a regular expression matching the URL of the range file in the page at `source.url` |
| `regions` | yes | the place of each region of the operator |
| `skip` | no | the regions left out on purpose |

An unknown field is an error.

## Source

The range file is a JSON document. When the operator keeps it at a fixed address, `source.url` is that address.

Some operators change the address at each publication, as Microsoft does every week. `source.url` is then the page that links to the file and `source.link` the pattern of the link. The pattern must match one URL in the page. The page may repeat it.

## Extract

`extract` is a [jq](https://jqlang.org/manual/) filter, run by [jaq](https://github.com/01mf02/jaq) with its standard library. It reads the range file and gives one object per prefix:

```json
{"region": "eu-frankfurt-1", "prefix": "79.76.96.0/19"}
```

`region` is the operator's own identifier of the region. `prefix` is an IPv4 or IPv6 prefix, or a single address. Any other output is an error.

The filter also chooses what goes in the geofeed. The Azure filter above keeps the `AzureCloud.<region>` tags and drops the tags of the services, which list the same prefixes again.

## Regions

`regions` gives a place to each region identifier the filter outputs:

| Field | Required | Value |
|---|---|---|
| `country` | yes | an ISO 3166-1 alpha-2 code |
| `region` | no | an ISO 3166-2 code of that country, such as `US-VA` |
| `city` | no | the name of the city |

The range files name regions and say nothing of where they are, so this table is the only part written by hand. It comes from the operator's documentation: a field the operator does not document is left out.

A region the operator adds later is in neither `regions` nor `skip`. Its prefixes are left out of the geofeed and listed in the report until the definition gets the region. `skip` holds the regions known to have no documented place, so that they stop being reported.

## AS numbers

A derived geofeed is not referenced from the registry, so geoip-builder treats it as an unanchored geofeed: it keeps an entry only when one of the ASes in `asn` announces it. `geoip-builder build` logs the origins it saw for the entries it dropped, which is how to find an AS missing from the list.

## Adding an operator

Open a pull request that adds its definition to `operators`. When a pull request changes that directory, the CI generates every geofeed from the operators' files, so a definition that cannot be read or gives no prefix fails before the merge.

The definition takes effect with the next release. The [geofeeds](https://github.com/opengeoip/geofeeds) repository runs the latest release every day.

A released binary can also read the definitions from a directory, to try one without building:

```sh
geofeed-builder generate --definitions operators --output-dir feeds
```
