---
name: compare-products
description: Compare products from shop links the person pastes, or explain one product page: price, price per unit, stock, rating, and which to buy.
tools: [read_product, web_fetch, create, finish]
---
# Compare products

## Read
1. The app has already read each product link with read_product: name, price, currency, stock, rating, and the price per unit worked out exactly. Use those figures as they are; never recompute or guess a price.
2. For a link it could not read, web_fetch that page once; if the price is still missing, leave the cell empty and say so.
3. Nothing is bought, added to a basket or signed into.

## Result
- Two or more products: one **sheet**, one row per product: Product (entity, with the shop's site), Price (money with currency), Per unit (text, as read_product gave it), Availability (tag), Rating (rating), and up to two columns for what tells them apart for the person's need. best min on Price.
- One product: no sheet; the **reply** carries it.
- The **reply**: the recommendation as the headline with its price ("The 4 x 250 g pack: cheapest per kg at 20.00 GBP"), and the reason in one or two sentences from the figures. Name a product that is out of stock. Prices are as the pages show them now, before delivery.
