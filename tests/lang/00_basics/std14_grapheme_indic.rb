# Unicode 15.1 GB9c: Indic conjunct break (consonant + virama + consonant is one grapheme)
p "त्र".grapheme_clusters.size
p "á̂b".grapheme_clusters
p "각x".grapheme_clusters.size
p "क्षि".grapheme_clusters.size
p "क्‍ष".grapheme_clusters.size
p "क् ष".grapheme_clusters.size
p "कष".grapheme_clusters.size
p "\u{1F1EF}\u{1F1F5}\u{1F1FA}\u{1F1F8}".grapheme_clusters.size
p "éx".each_grapheme_cluster.to_a.map(&:size)
